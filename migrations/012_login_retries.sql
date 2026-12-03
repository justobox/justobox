ALTER TABLE justobox.browser_sessions ADD COLUMN IF NOT EXISTS attempt_key text;
CREATE UNIQUE INDEX IF NOT EXISTS browser_sessions_identity_attempt
    ON justobox.browser_sessions(identity_id,attempt_key) WHERE attempt_key IS NOT NULL;

-- Keep verified-identity checks, session replacement, and the cap atomic under
-- the identity lock without granting the runtime role direct session writes.

CREATE OR REPLACE FUNCTION justobox.issue_session(who bigint, generation bigint, expected_hash text, token text, agent text, address text, login_key text)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
DECLARE owner justobox.auth_identities;
BEGIN
    SELECT * INTO owner FROM justobox.auth_identities WHERE id=who FOR NO KEY UPDATE;
    IF NOT FOUND OR NOT owner.enabled OR owner.version <> generation
       OR NOT EXISTS (SELECT 1 FROM justobox.accounts WHERE tenant_id=owner.tenant_id AND account_id=owner.account_id AND active)
       OR NOT EXISTS (SELECT 1 FROM justobox.password_credentials WHERE identity_id=who AND password_hash=expected_hash)
       OR token !~ '^[0-9a-f]{64}$' OR login_key IS NULL OR login_key !~ '^[0-9a-f]{32}$' THEN RETURN false; END IF;
    DELETE FROM justobox.browser_sessions WHERE identity_id=who AND
        (attempt_key=login_key OR revoked OR expires_at <= statement_timestamp() OR last_seen <= statement_timestamp()-interval '30 days' OR identity_version <> generation);
    IF (SELECT count(*) FROM justobox.browser_sessions WHERE identity_id=who) >= 8 THEN RETURN false; END IF;
    INSERT INTO justobox.browser_sessions(token_hash,identity_id,identity_version,browser,ip,attempt_key)
        VALUES(sha256(convert_to(token,'UTF8')),who,generation,agent,address::inet,login_key);
    PERFORM justobox.record_auth_event(who,'login_success',agent,address);
    RETURN true;
END $fn$;

REVOKE EXECUTE ON FUNCTION justobox.issue_session(bigint,bigint,text,text,text,text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.issue_session(bigint,bigint,text,text,text,text,text) TO justobox_runtime;
DROP FUNCTION justobox.issue_session(bigint,bigint,text,text,text,text);

-- Lock the account and identity before locking its session. Password changes
-- and same-key sign-in retries can invalidate sessions while holding the identity.
-- The runtime cannot read session credentials or acquire the account row lock.
CREATE OR REPLACE FUNCTION justobox.lock_browser_sender(token text)
RETURNS TABLE(tenant_id bigint, account_id bigint, address text)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
DECLARE owner justobox.auth_identities; mailbox justobox.accounts;
BEGIN
    IF token IS NULL OR token !~ '^[0-9a-f]{64}$' THEN RETURN; END IF;
    SELECT i.* INTO owner
    FROM justobox.browser_sessions s JOIN justobox.auth_identities i ON i.id=s.identity_id
    WHERE s.token_hash=sha256(convert_to(token,'UTF8')) AND i.enabled
        AND s.identity_version=i.version AND NOT s.revoked
        AND s.expires_at>statement_timestamp() AND s.last_seen>statement_timestamp()-interval '30 days';
    IF NOT FOUND THEN RETURN; END IF;

    SELECT a.* INTO mailbox FROM justobox.accounts a
    WHERE a.tenant_id=owner.tenant_id AND a.account_id=owner.account_id AND a.active
    FOR UPDATE;
    IF NOT FOUND THEN RETURN; END IF;

    PERFORM 1 FROM justobox.auth_identities i WHERE i.id=owner.id AND i.version=owner.version
        AND i.tenant_id=mailbox.tenant_id AND i.account_id=mailbox.account_id AND i.enabled FOR SHARE;
    IF NOT FOUND THEN RETURN; END IF;

    RETURN QUERY SELECT mailbox.tenant_id, mailbox.account_id, mailbox.address
    FROM justobox.session_identity(token) caller WHERE caller.identity_id=owner.id;
END $fn$;

REVOKE ALL ON FUNCTION justobox.lock_browser_sender(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.lock_browser_sender(text) TO justobox_runtime;

INSERT INTO justobox.schema_version(version) VALUES(12) ON CONFLICT DO NOTHING;
