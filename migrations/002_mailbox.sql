CREATE TABLE IF NOT EXISTS justobox.accounts (
    tenant_id bigint NOT NULL CHECK (tenant_id > 0),
    account_id bigint NOT NULL CHECK (account_id > 0),
    active boolean NOT NULL DEFAULT true,
    is_instance_admin boolean NOT NULL DEFAULT false,
    address text NOT NULL UNIQUE,
    PRIMARY KEY (tenant_id, account_id)
);
CREATE TABLE IF NOT EXISTS justobox.messages (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    received_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    -- The runtime has INSERT access. Bound stored payloads even when a write
    -- arrives through SQL without passing through the Rust SMTP size limit.
    raw_message bytea NOT NULL CHECK (octet_length(raw_message) BETWEEN 1 AND 10485760),
    FOREIGN KEY (tenant_id, account_id) REFERENCES justobox.accounts (tenant_id, account_id)
);
CREATE INDEX IF NOT EXISTS messages_mailbox ON justobox.messages (tenant_id, account_id, id DESC);
ALTER TABLE justobox.messages ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.messages FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS mailbox_scope ON justobox.messages;
CREATE POLICY mailbox_scope ON justobox.messages TO justobox_runtime
    USING (
        tenant_id = NULLIF(current_setting('justobox.tenant_id', true), '')::bigint
        AND account_id = NULLIF(current_setting('justobox.account_id', true), '')::bigint
    )
    WITH CHECK (
        tenant_id = NULLIF(current_setting('justobox.tenant_id', true), '')::bigint
        AND account_id = NULLIF(current_setting('justobox.account_id', true), '')::bigint
    );
GRANT SELECT ON justobox.accounts TO justobox_runtime;
GRANT SELECT, INSERT ON justobox.messages TO justobox_runtime;
GRANT USAGE ON SEQUENCE justobox.messages_id_seq TO justobox_runtime;
ALTER TABLE justobox.schema_version DROP CONSTRAINT schema_version_version_check;
ALTER TABLE justobox.schema_version ADD CONSTRAINT schema_version_version_check CHECK (version > 0);
INSERT INTO justobox.schema_version (version) VALUES (2) ON CONFLICT DO NOTHING;
