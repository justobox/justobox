CREATE TABLE IF NOT EXISTS justobox.attachment_uploads (
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    expires_at timestamptz NOT NULL,
    retained_until timestamptz,
    cleanup_retry_at timestamptz,
    size_bytes bigint NOT NULL CHECK (size_bytes > 0),
    finalized boolean NOT NULL DEFAULT false,
    deleting boolean NOT NULL DEFAULT false,
    id text NOT NULL CHECK (id ~ '^[0-9a-f]{32}$'),
    object_token text NOT NULL CHECK (object_token ~ '^[0-9a-f]{64}$'),
    digest bytea NOT NULL CHECK (octet_length(digest) = 32),
    filename text NOT NULL CHECK (filename <> ''),
    PRIMARY KEY (tenant_id, account_id, id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES justobox.accounts (tenant_id, account_id)
);

ALTER TABLE justobox.attachment_uploads ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.attachment_uploads FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS attachment_upload_scope ON justobox.attachment_uploads;
CREATE POLICY attachment_upload_scope ON justobox.attachment_uploads TO justobox_runtime
USING (tenant_id = NULLIF(current_setting('justobox.tenant_id', true), '')::bigint
   AND account_id = NULLIF(current_setting('justobox.account_id', true), '')::bigint);
GRANT SELECT, INSERT, UPDATE (expires_at, finalized, deleting, retained_until, cleanup_retry_at), DELETE ON justobox.attachment_uploads TO justobox_runtime;
CREATE INDEX IF NOT EXISTS attachment_expiry ON justobox.attachment_uploads (expires_at);

CREATE TABLE IF NOT EXISTS justobox.sent_attachment_refs (
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    send_id bigint NOT NULL,
    position bigint NOT NULL CHECK (position > 0),
    upload_id text NOT NULL,
    PRIMARY KEY (tenant_id, account_id, send_id, position),
    -- References have no lifetime apart from the Sent copy. The S3 object
    -- has its own cleanup workflow after the last reference is removed.
    FOREIGN KEY (tenant_id, account_id, send_id)
        REFERENCES justobox.sent_messages (tenant_id, account_id, id) ON DELETE CASCADE,
    FOREIGN KEY (tenant_id, account_id, upload_id)
        REFERENCES justobox.attachment_uploads (tenant_id, account_id, id)
);
CREATE INDEX IF NOT EXISTS sent_attachment_upload
    ON justobox.sent_attachment_refs (tenant_id, account_id, upload_id);
ALTER TABLE justobox.sent_attachment_refs ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.sent_attachment_refs FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS sent_attachment_scope ON justobox.sent_attachment_refs;
CREATE POLICY sent_attachment_scope ON justobox.sent_attachment_refs TO justobox_runtime
USING (tenant_id = NULLIF(current_setting('justobox.tenant_id', true), '')::bigint
   AND account_id = NULLIF(current_setting('justobox.account_id', true), '')::bigint);
GRANT SELECT, INSERT ON justobox.sent_attachment_refs TO justobox_runtime;

INSERT INTO justobox.schema_version(version) VALUES(21) ON CONFLICT DO NOTHING;
