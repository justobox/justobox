CREATE TABLE IF NOT EXISTS justobox.mail_folders (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    deleted_at timestamptz,
    FOREIGN KEY (tenant_id, account_id) REFERENCES justobox.accounts (tenant_id, account_id)
);
CREATE UNIQUE INDEX IF NOT EXISTS mail_folders_active_name
    ON justobox.mail_folders (tenant_id, account_id, lower(name)) WHERE deleted_at IS NULL;
ALTER TABLE justobox.mail_folders ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.mail_folders FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS mail_folders_scope ON justobox.mail_folders;
CREATE POLICY mail_folders_scope ON justobox.mail_folders TO justobox_runtime
    USING (
        tenant_id = NULLIF(current_setting('justobox.tenant_id', true), '')::bigint
        AND account_id = NULLIF(current_setting('justobox.account_id', true), '')::bigint
    );
DROP POLICY IF EXISTS mail_folders_deleted_only ON justobox.mail_folders;
CREATE POLICY mail_folders_deleted_only ON justobox.mail_folders AS RESTRICTIVE
    FOR DELETE TO justobox_runtime USING (deleted_at IS NOT NULL);
GRANT SELECT, INSERT, DELETE ON justobox.mail_folders TO justobox_runtime;
GRANT UPDATE (deleted_at) ON justobox.mail_folders TO justobox_runtime;
GRANT USAGE ON SEQUENCE justobox.mail_folders_id_seq TO justobox_runtime;

ALTER TABLE justobox.messages
    ADD COLUMN IF NOT EXISTS folder_override text,
    ADD COLUMN IF NOT EXISTS move_revision bigint NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS is_read boolean NOT NULL DEFAULT false;
ALTER TABLE justobox.sent_messages
    ADD COLUMN IF NOT EXISTS folder_override text,
    ADD COLUMN IF NOT EXISTS move_revision bigint NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS is_read boolean NOT NULL DEFAULT true;
GRANT UPDATE (folder_override, move_revision, is_read)
    ON justobox.messages, justobox.sent_messages TO justobox_runtime;

CREATE INDEX IF NOT EXISTS messages_folder_override
    ON justobox.messages (tenant_id, account_id, folder_override, received_at DESC, id DESC)
    WHERE folder_override IS NOT NULL;
CREATE INDEX IF NOT EXISTS sent_messages_folder_override
    ON justobox.sent_messages (tenant_id, account_id, folder_override, created_at DESC, id DESC)
    WHERE folder_override IS NOT NULL;

INSERT INTO justobox.schema_version(version) VALUES(24) ON CONFLICT DO NOTHING;
