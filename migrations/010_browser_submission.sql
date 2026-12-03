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
