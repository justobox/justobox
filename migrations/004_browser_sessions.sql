-- Identities belong to accounts; password material is separate from sessions.
-- Future provider identities and MFA must finish their checks before issuing a session.
-- Put eight-byte fixed-width fields first, then smaller fixed-width and variable fields
-- to avoid padding before bigint and timestamptz values in newly created tables.
CREATE TABLE IF NOT EXISTS justobox.auth_identities (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    version bigint NOT NULL DEFAULT 1,
    enabled boolean NOT NULL DEFAULT true,
    method text NOT NULL CHECK (method = 'password'),
    subject text NOT NULL CHECK (octet_length(subject) BETWEEN 1 AND 254),
    UNIQUE (method, subject),
    FOREIGN KEY (tenant_id, account_id) REFERENCES justobox.accounts
);
CREATE TABLE IF NOT EXISTS justobox.password_credentials (
    identity_id bigint PRIMARY KEY REFERENCES justobox.auth_identities,
    password_hash text NOT NULL CHECK (octet_length(password_hash) BETWEEN 1 AND 512)
);
CREATE TABLE IF NOT EXISTS justobox.browser_sessions (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    identity_id bigint NOT NULL REFERENCES justobox.auth_identities,
    identity_version bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    last_seen timestamptz NOT NULL DEFAULT statement_timestamp(),
    expires_at timestamptz NOT NULL DEFAULT statement_timestamp() + interval '180 days',
    revoked boolean NOT NULL DEFAULT false,
    token_hash bytea UNIQUE NOT NULL CHECK (octet_length(token_hash) = 32),
    browser text NOT NULL CHECK (octet_length(browser) <= 512),
    ip inet NOT NULL
);
CREATE INDEX IF NOT EXISTS browser_sessions_identity ON justobox.browser_sessions (identity_id);
CREATE TABLE IF NOT EXISTS justobox.auth_events (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    identity_id bigint REFERENCES justobox.auth_identities,
    tenant_id bigint,
    account_id bigint,
    occurred_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    method text,
    event text NOT NULL CHECK (event IN ('login_success','login_failure','session_revoked','logout')),
    browser text NOT NULL CHECK (octet_length(browser) <= 512),
    ip inet NOT NULL
);
CREATE INDEX IF NOT EXISTS auth_events_account ON justobox.auth_events (tenant_id, account_id, id DESC);
CREATE TABLE IF NOT EXISTS justobox.login_budget (
    window_start timestamptz NOT NULL DEFAULT statement_timestamp(),
    attempts integer NOT NULL DEFAULT 0,
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton)
);
INSERT INTO justobox.login_budget DEFAULT VALUES ON CONFLICT DO NOTHING;

CREATE OR REPLACE FUNCTION justobox.invalidate_password_sessions()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog AS $fn$
BEGIN
    UPDATE justobox.auth_identities SET version = version + 1 WHERE id = NEW.identity_id;
    RETURN NEW;
END $fn$;
CREATE OR REPLACE FUNCTION justobox.invalidate_account_sessions()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog AS $fn$
BEGIN
    IF NEW.active IS DISTINCT FROM OLD.active THEN
        UPDATE justobox.auth_identities SET version = version + 1
        WHERE tenant_id = NEW.tenant_id AND account_id = NEW.account_id;
    END IF;
    RETURN NEW;
END $fn$;
CREATE OR REPLACE FUNCTION justobox.invalidate_identity_sessions()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog AS $fn$
BEGIN
    IF (NEW.enabled,NEW.method,NEW.subject,NEW.tenant_id,NEW.account_id)
       IS DISTINCT FROM (OLD.enabled,OLD.method,OLD.subject,OLD.tenant_id,OLD.account_id) THEN
        NEW.version = OLD.version + 1;
    END IF;
    RETURN NEW;
END $fn$;
DROP TRIGGER IF EXISTS identity_session_invalidation ON justobox.auth_identities;
CREATE TRIGGER identity_session_invalidation BEFORE UPDATE ON justobox.auth_identities
    FOR EACH ROW EXECUTE FUNCTION justobox.invalidate_identity_sessions();
DROP TRIGGER IF EXISTS password_rotation ON justobox.password_credentials;
CREATE TRIGGER password_rotation AFTER UPDATE ON justobox.password_credentials
    FOR EACH ROW EXECUTE FUNCTION justobox.invalidate_password_sessions();
DROP TRIGGER IF EXISTS account_session_invalidation ON justobox.accounts;
CREATE TRIGGER account_session_invalidation AFTER UPDATE ON justobox.accounts
    FOR EACH ROW EXECUTE FUNCTION justobox.invalidate_account_sessions();

CREATE OR REPLACE FUNCTION justobox.login_lookup(username text)
RETURNS TABLE (allowed boolean, identity_id bigint, identity_version bigint, password_hash text)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
DECLARE budget justobox.login_budget;
BEGIN
    UPDATE justobox.login_budget SET
        attempts = CASE WHEN window_start < statement_timestamp()-interval '5 minutes' THEN 1 ELSE attempts+1 END,
        window_start = CASE WHEN window_start < statement_timestamp()-interval '5 minutes' THEN statement_timestamp() ELSE window_start END
    WHERE singleton RETURNING * INTO budget;
    IF budget.attempts > 60 THEN
        RETURN QUERY SELECT false, NULL::bigint, NULL::bigint, NULL::text;
        RETURN;
    END IF;
    RETURN QUERY SELECT true, i.id, i.version, p.password_hash
    FROM (SELECT 1) AS seed LEFT JOIN
    (justobox.auth_identities i JOIN justobox.password_credentials p ON p.identity_id=i.id
        JOIN justobox.accounts a USING (tenant_id,account_id))
    ON i.subject=username AND i.method='password' AND i.enabled AND a.active;
END $fn$;

CREATE OR REPLACE FUNCTION justobox.record_auth_event(who bigint, kind text, agent text, address text)
RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
BEGIN
    -- Freeze event ownership and method; rebinding an identity cannot move private history.
    INSERT INTO justobox.auth_events(identity_id,tenant_id,account_id,method,event,browser,ip)
        SELECT who,i.tenant_id,i.account_id,i.method,kind,agent,address::inet
        FROM (SELECT 1) seed LEFT JOIN justobox.auth_identities i ON i.id=who;
    DELETE FROM justobox.auth_events WHERE occurred_at < statement_timestamp()-interval '90 days'
        OR id <= (SELECT max(id)-10000 FROM justobox.auth_events);
END $fn$;

CREATE OR REPLACE FUNCTION justobox.issue_session(who bigint, generation bigint, expected_hash text, token text, agent text, address text)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
DECLARE owner justobox.auth_identities;
BEGIN
    SELECT * INTO owner FROM justobox.auth_identities WHERE id=who FOR UPDATE;
    IF NOT FOUND OR NOT owner.enabled OR owner.version <> generation
       OR NOT EXISTS (SELECT 1 FROM justobox.accounts WHERE tenant_id=owner.tenant_id AND account_id=owner.account_id AND active)
       OR NOT EXISTS (SELECT 1 FROM justobox.password_credentials WHERE identity_id=who AND password_hash=expected_hash)
       OR token !~ '^[0-9a-f]{64}$' THEN RETURN false; END IF;
    DELETE FROM justobox.browser_sessions WHERE identity_id=who AND
        (revoked OR expires_at <= statement_timestamp() OR last_seen <= statement_timestamp()-interval '30 days' OR identity_version <> generation);
    IF (SELECT count(*) FROM justobox.browser_sessions WHERE identity_id=who) >= 8 THEN RETURN false; END IF;
    INSERT INTO justobox.browser_sessions(token_hash,identity_id,identity_version,browser,ip)
        VALUES(sha256(convert_to(token,'UTF8')),who,generation,agent,address::inet);
    PERFORM justobox.record_auth_event(who,'login_success',agent,address);
    RETURN true;
END $fn$;

CREATE OR REPLACE FUNCTION justobox.session_identity(token text)
RETURNS TABLE (tenant_id bigint, account_id bigint, session_id bigint, identity_id bigint)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
DECLARE session justobox.browser_sessions; owner justobox.auth_identities;
BEGIN
    IF token !~ '^[0-9a-f]{64}$' THEN RETURN; END IF;
    SELECT * INTO session FROM justobox.browser_sessions WHERE token_hash=sha256(convert_to(token,'UTF8')) FOR UPDATE;
    IF NOT FOUND OR session.revoked OR session.expires_at <= statement_timestamp()
       OR session.last_seen <= statement_timestamp()-interval '30 days' THEN RETURN; END IF;
    SELECT * INTO owner FROM justobox.auth_identities WHERE id=session.identity_id;
    IF NOT FOUND OR NOT owner.enabled OR owner.version <> session.identity_version
        OR NOT EXISTS (SELECT 1 FROM justobox.accounts a WHERE a.tenant_id=owner.tenant_id AND a.account_id=owner.account_id AND a.active)
        THEN RETURN; END IF;
    IF session.last_seen < statement_timestamp()-interval '1 minute' THEN
        UPDATE justobox.browser_sessions SET last_seen=statement_timestamp() WHERE id=session.id;
    END IF;
    RETURN QUERY SELECT owner.tenant_id,owner.account_id,session.id,owner.id;
END $fn$;

CREATE OR REPLACE FUNCTION justobox.list_sessions(token text)
RETURNS json LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
    SELECT json_build_object('sessions',coalesce(json_agg(row_to_json(item)), '[]'::json))
    FROM (SELECT s.id::text, s.id=caller.session_id AS current, i.method,
        s.browser, host(s.ip) AS ip, s.created_at AS "createdAt", s.last_seen AS "lastSeen", s.expires_at AS "expiresAt"
        FROM justobox.session_identity(token) caller JOIN justobox.auth_identities i
            ON i.tenant_id=caller.tenant_id AND i.account_id=caller.account_id
        JOIN justobox.browser_sessions s ON s.identity_id=i.id
        WHERE i.enabled AND s.identity_version=i.version AND NOT s.revoked
            AND s.expires_at>statement_timestamp() AND s.last_seen>statement_timestamp()-interval '30 days'
        ORDER BY s.id DESC LIMIT 100) item
$fn$;

CREATE OR REPLACE FUNCTION justobox.list_auth_events(token text)
RETURNS json LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
    SELECT json_build_object('events',coalesce(json_agg(row_to_json(item)), '[]'::json))
    FROM (SELECT e.event,e.occurred_at AS "occurredAt",e.browser,host(e.ip) AS ip,e.method
        FROM justobox.session_identity(token) caller JOIN justobox.auth_events e
            ON e.tenant_id=caller.tenant_id AND e.account_id=caller.account_id
        WHERE e.occurred_at>statement_timestamp()-interval '90 days'
        ORDER BY e.id DESC LIMIT 50) item
$fn$;

CREATE OR REPLACE FUNCTION justobox.revoke_session(token text, target bigint, kind text, agent text, address text)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
DECLARE caller record; victim justobox.browser_sessions;
BEGIN
    SELECT * INTO caller FROM justobox.session_identity(token);
    IF NOT FOUND THEN RETURN false; END IF;
    SELECT s.* INTO victim FROM justobox.browser_sessions s JOIN justobox.auth_identities i ON i.id=s.identity_id
        WHERE s.id=coalesce(target,caller.session_id) AND i.tenant_id=caller.tenant_id AND i.account_id=caller.account_id;
    IF NOT FOUND THEN RETURN false; END IF;
    UPDATE justobox.browser_sessions SET revoked=true WHERE id=victim.id;
    PERFORM justobox.record_auth_event(victim.identity_id,kind,agent,address);
    RETURN true;
END $fn$;

REVOKE ALL ON FUNCTION justobox.invalidate_password_sessions(),justobox.invalidate_account_sessions(),justobox.invalidate_identity_sessions(),
    justobox.login_lookup(text),justobox.record_auth_event(bigint,text,text,text),
    justobox.issue_session(bigint,bigint,text,text,text,text),justobox.session_identity(text),
    justobox.list_sessions(text),justobox.list_auth_events(text),justobox.revoke_session(text,bigint,text,text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.login_lookup(text),justobox.record_auth_event(bigint,text,text,text),
    justobox.issue_session(bigint,bigint,text,text,text,text),justobox.session_identity(text),
    justobox.list_sessions(text),justobox.list_auth_events(text),justobox.revoke_session(text,bigint,text,text,text) TO justobox_runtime;
INSERT INTO justobox.schema_version (version) VALUES (4) ON CONFLICT DO NOTHING;
