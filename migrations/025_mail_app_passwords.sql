CREATE TABLE IF NOT EXISTS justobox.mail_app_passwords (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    revoke_revision bigint NOT NULL DEFAULT 0,
    deleted_at timestamptz,
    secret_hash bytea NOT NULL CHECK (octet_length(secret_hash) = 32),
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    FOREIGN KEY (tenant_id, account_id) REFERENCES justobox.accounts (tenant_id, account_id)
);
CREATE INDEX IF NOT EXISTS mail_app_password_owner
    ON justobox.mail_app_passwords (tenant_id, account_id, id);
ALTER TABLE justobox.mail_app_passwords ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.mail_app_passwords FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS mail_app_password_owner ON justobox.mail_app_passwords;
CREATE POLICY mail_app_password_owner ON justobox.mail_app_passwords TO justobox_runtime
    USING (
        tenant_id = NULLIF(current_setting('justobox.tenant_id', true), '')::bigint
        AND account_id = NULLIF(current_setting('justobox.account_id', true), '')::bigint
        AND EXISTS (SELECT 1 FROM justobox.accounts AS a
                    WHERE a.tenant_id = mail_app_passwords.tenant_id
                    AND a.account_id = mail_app_passwords.account_id AND a.active)
    );
DROP POLICY IF EXISTS mail_app_password_deleted_only ON justobox.mail_app_passwords;
CREATE POLICY mail_app_password_deleted_only ON justobox.mail_app_passwords AS RESTRICTIVE
    FOR DELETE TO justobox_runtime USING (deleted_at IS NOT NULL);
GRANT SELECT, INSERT, DELETE ON justobox.mail_app_passwords TO justobox_runtime;
GRANT UPDATE (deleted_at, revoke_revision) ON justobox.mail_app_passwords TO justobox_runtime;
GRANT USAGE ON SEQUENCE justobox.mail_app_passwords_id_seq TO justobox_runtime;
INSERT INTO justobox.schema_version(version) VALUES(25) ON CONFLICT DO NOTHING;
