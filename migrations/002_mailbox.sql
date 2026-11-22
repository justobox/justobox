CREATE TABLE IF NOT EXISTS julim.accounts (
    tenant_id bigint NOT NULL CHECK (tenant_id > 0),
    account_id bigint NOT NULL CHECK (account_id > 0),
    address text NOT NULL UNIQUE CHECK (octet_length(address) BETWEEN 3 AND 254),
    active boolean NOT NULL DEFAULT true,
    PRIMARY KEY (tenant_id, account_id)
);
CREATE TABLE IF NOT EXISTS julim.messages (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    raw_message bytea NOT NULL CHECK (octet_length(raw_message) BETWEEN 1 AND 10485760),
    received_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (tenant_id, account_id) REFERENCES julim.accounts (tenant_id, account_id)
);
CREATE INDEX IF NOT EXISTS messages_mailbox ON julim.messages (tenant_id, account_id, id DESC);
ALTER TABLE julim.messages ENABLE ROW LEVEL SECURITY;
ALTER TABLE julim.messages FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS mailbox_scope ON julim.messages;
CREATE POLICY mailbox_scope ON julim.messages TO julim_runtime
    USING (
        tenant_id = NULLIF(current_setting('julim.tenant_id', true), '')::bigint
        AND account_id = NULLIF(current_setting('julim.account_id', true), '')::bigint
    )
    WITH CHECK (
        tenant_id = NULLIF(current_setting('julim.tenant_id', true), '')::bigint
        AND account_id = NULLIF(current_setting('julim.account_id', true), '')::bigint
    );
GRANT SELECT ON julim.accounts TO julim_runtime;
GRANT SELECT, INSERT ON julim.messages TO julim_runtime;
GRANT USAGE ON SEQUENCE julim.messages_id_seq TO julim_runtime;
ALTER TABLE julim.schema_version DROP CONSTRAINT schema_version_version_check;
ALTER TABLE julim.schema_version ADD CONSTRAINT schema_version_version_check CHECK (version > 0);
INSERT INTO julim.schema_version (version) VALUES (2) ON CONFLICT DO NOTHING;
