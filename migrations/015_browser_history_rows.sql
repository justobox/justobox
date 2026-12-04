-- Validate the caller and expose only account-scoped device rows. Ordinary
-- runtime SQL cannot read session credentials or private device activity.
-- Enforce the inactivity cutoff and row ceiling even for direct SQL calls.
-- Scalar timestamp conversion preserves the browser API's timestamp spelling.
CREATE OR REPLACE FUNCTION justobox.session_rows(token text)
RETURNS TABLE (id text, is_current boolean, method text, browser text, ip text,
               created_at text, last_seen text, expires_at text)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
    SELECT s.id::text, s.id = caller.session_id, i.method, s.browser, host(s.ip),
           to_json(s.created_at) #>> '{}', to_json(s.last_seen) #>> '{}', to_json(s.expires_at) #>> '{}'
    FROM justobox.session_identity(token) caller
    JOIN justobox.auth_identities i ON i.tenant_id = caller.tenant_id AND i.account_id = caller.account_id
    JOIN justobox.browser_sessions s ON s.identity_id = i.id
    WHERE i.enabled AND s.identity_version = i.version AND NOT s.revoked
        AND s.expires_at > statement_timestamp() AND s.last_seen > statement_timestamp() - interval '30 days'
    ORDER BY s.id DESC LIMIT 100
$fn$;

-- Enforce the history window and row ceiling at the private event boundary
-- so a direct SQL call cannot request older events or a larger result.
CREATE OR REPLACE FUNCTION justobox.auth_event_rows(token text)
RETURNS TABLE (event text, occurred_at text, browser text, ip text, method text)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
    SELECT e.event, to_json(e.occurred_at) #>> '{}', e.browser, host(e.ip), e.method
    FROM justobox.session_identity(token) caller
    JOIN justobox.auth_events e ON e.tenant_id = caller.tenant_id AND e.account_id = caller.account_id
    WHERE e.occurred_at > statement_timestamp() - interval '90 days'
    ORDER BY e.id DESC LIMIT 50
$fn$;

REVOKE ALL ON FUNCTION justobox.session_rows(text), justobox.auth_event_rows(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.session_rows(text), justobox.auth_event_rows(text) TO justobox_runtime;
DROP FUNCTION IF EXISTS justobox.list_sessions(text);
DROP FUNCTION IF EXISTS justobox.list_auth_events(text);
DROP FUNCTION IF EXISTS justobox.browser_submission_identity(text);

INSERT INTO justobox.schema_version (version) VALUES (15) ON CONFLICT DO NOTHING;
