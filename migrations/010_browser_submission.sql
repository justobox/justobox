-- The runtime cannot lock account rows or read browser credential tables.
-- This boundary validates the session and serializes submission with SMTP and dispatch.
CREATE OR REPLACE FUNCTION justobox.browser_submission_identity(token text)
RETURNS TABLE(tenant_id bigint, account_id bigint, address text, message_date text, message_id text)
LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
    SELECT a.tenant_id, a.account_id, a.address,
           to_char(statement_timestamp() AT TIME ZONE 'UTC', 'DD Mon YYYY HH24:MI:SS') || ' +0000', gen_random_uuid()::text
    FROM justobox.session_identity(token) caller
    JOIN justobox.accounts a USING(tenant_id,account_id)
    JOIN justobox.browser_sessions s ON s.id=caller.session_id
    JOIN justobox.auth_identities i ON i.id=s.identity_id
    WHERE a.active AND i.enabled AND i.version=s.identity_version
    FOR UPDATE OF a FOR SHARE OF i
$fn$;
REVOKE ALL ON FUNCTION justobox.browser_submission_identity(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.browser_submission_identity(text) TO justobox_runtime;

CREATE TABLE IF NOT EXISTS justobox.browser_send_keys (
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    local_count integer NOT NULL CHECK (local_count >= 0),
    queued_count integer NOT NULL CHECK (queued_count >= 0),
    key text NOT NULL CHECK (key ~ '^[0-9a-f]{32}$'),
    fingerprint bytea NOT NULL CHECK (octet_length(fingerprint)=32),
    PRIMARY KEY (tenant_id,account_id,key),
    FOREIGN KEY (tenant_id,account_id) REFERENCES justobox.accounts(tenant_id,account_id)
);
ALTER TABLE justobox.browser_send_keys ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.browser_send_keys FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS browser_send_scope ON justobox.browser_send_keys;
CREATE POLICY browser_send_scope ON justobox.browser_send_keys TO justobox_runtime
USING (tenant_id = NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
   AND account_id = NULLIF(current_setting('justobox.account_id',true),'')::bigint);
GRANT SELECT, INSERT, DELETE ON justobox.browser_send_keys TO justobox_runtime;

INSERT INTO justobox.schema_version(version) VALUES(10) ON CONFLICT DO NOTHING;
