-- Administrator password reset links reuse the first-run link storage: a single
-- outstanding link, a 30-minute expiry, and only the SHA-256 digest is stored.
ALTER TABLE justobox.first_run_setup
    ADD COLUMN IF NOT EXISTS reset boolean NOT NULL DEFAULT false;

GRANT SELECT (reset) ON justobox.first_run_setup TO justobox_runtime;

-- A reset claim binds one link's write authorization to the redeeming transaction.
-- A committed claim makes that link permanently unusable; a rollback releases it.
-- Fixed-width columns precede the variable-width key to limit row padding.
CREATE TABLE IF NOT EXISTS justobox.admin_reset_claim (
    claimed_by xid8 NOT NULL,
    token_hash bytea PRIMARY KEY
);
GRANT SELECT (claimed_by, token_hash) ON justobox.admin_reset_claim TO justobox_runtime;

-- The runtime may record a claim only inside a transaction that presents the
-- digest of an unexpired reset link. The primary key rejects reused tokens.
CREATE OR REPLACE VIEW justobox.admin_reset_grant AS
SELECT claimed_by, token_hash FROM justobox.admin_reset_claim
WHERE claimed_by = pg_current_xact_id_if_assigned()
  AND EXISTS (
      SELECT 1 FROM justobox.first_run_setup
      WHERE reset AND expires_at > statement_timestamp()
        AND token_hash = sha256(convert_to(current_setting('justobox.setup_token', true), 'UTF8'))
  )
WITH LOCAL CHECK OPTION;
REVOKE ALL ON justobox.admin_reset_grant FROM PUBLIC;
GRANT INSERT ON justobox.admin_reset_grant TO justobox_runtime;

-- Within the claiming transaction only, the runtime may replace the password
-- hash of the instance administrator whose exact address was also presented.
CREATE OR REPLACE VIEW justobox.admin_credential AS
SELECT p.identity_id, p.password_hash
FROM justobox.password_credentials p
WHERE EXISTS (
    SELECT 1 FROM justobox.auth_identities i
    JOIN justobox.accounts a ON a.tenant_id = i.tenant_id AND a.account_id = i.account_id
    WHERE i.id = p.identity_id AND a.is_instance_admin
      AND i.method = 'password' AND i.enabled
      AND i.subject = current_setting('justobox.setup_email', true)
)
  AND EXISTS (
      SELECT 1 FROM justobox.admin_reset_claim
      WHERE claimed_by = pg_current_xact_id_if_assigned()
        AND token_hash = sha256(convert_to(current_setting('justobox.setup_token', true), 'UTF8'))
  )
WITH LOCAL CHECK OPTION;
REVOKE ALL ON justobox.admin_credential FROM PUBLIC;
GRANT UPDATE (password_hash) ON justobox.admin_credential TO justobox_runtime;

-- The runtime redeems reset links by updating a password hash, which fires the
-- password_rotation trigger. That trigger must invalidate sessions for
-- identities the runtime itself cannot update, so it matches the execution
-- mode of the other authentication triggers' SECURITY DEFINER peers.
CREATE OR REPLACE FUNCTION justobox.invalidate_password_sessions()
RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $fn$
BEGIN
    UPDATE justobox.auth_identities SET version = version + 1 WHERE id = NEW.identity_id;
    RETURN NEW;
END $fn$;

INSERT INTO justobox.schema_version (version) VALUES (9) ON CONFLICT DO NOTHING;
