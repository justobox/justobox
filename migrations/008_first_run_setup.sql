ALTER TABLE justobox.accounts ADD COLUMN IF NOT EXISTS is_instance_admin boolean NOT NULL DEFAULT false;

CREATE TABLE IF NOT EXISTS justobox.first_run_setup (
    expires_at timestamptz,
    singleton boolean PRIMARY KEY CHECK (singleton),
    reset boolean NOT NULL DEFAULT false,
    token_hash bytea CHECK (octet_length(token_hash) = 32),
    CHECK ((token_hash IS NULL) = (expires_at IS NULL))
);

-- Existing installations are already initialized.
INSERT INTO justobox.first_run_setup (singleton)
SELECT true WHERE EXISTS (SELECT 1 FROM justobox.accounts)
ON CONFLICT DO NOTHING;

CREATE TABLE IF NOT EXISTS justobox.first_run_claim (
    claimed_by xid8 NOT NULL,
    singleton boolean PRIMARY KEY CHECK (singleton)
);

-- The runtime can check link status and the digest of a high-entropy token.
GRANT SELECT (expires_at, token_hash) ON justobox.first_run_setup TO justobox_runtime;
GRANT SELECT (singleton) ON justobox.first_run_claim TO justobox_runtime;

-- An insert-only claim binds write access to the current transaction. A
-- rollback releases it. Once committed, the claim permanently closes setup.
CREATE OR REPLACE VIEW justobox.setup_claim AS
SELECT claimed_by, singleton FROM justobox.first_run_claim
WHERE claimed_by = pg_current_xact_id_if_assigned()
  AND EXISTS (
      SELECT 1 FROM justobox.first_run_setup
      WHERE expires_at > statement_timestamp()
        AND token_hash = sha256(convert_to(current_setting('justobox.setup_token', true), 'UTF8'))
  )
  AND NOT EXISTS (SELECT 1 FROM justobox.accounts)
WITH LOCAL CHECK OPTION;

-- Bound addresses written directly through this runtime-visible view. Rust
-- validates address syntax and size for requests before opening a setup claim.
CREATE OR REPLACE VIEW justobox.setup_account AS
SELECT tenant_id, account_id, address, is_instance_admin FROM justobox.accounts
WHERE tenant_id = 1 AND account_id = 1 AND is_instance_admin
  AND octet_length(address) BETWEEN 3 AND 254
  AND EXISTS (
      SELECT 1 FROM justobox.first_run_claim WHERE claimed_by = pg_current_xact_id_if_assigned()
  )
WITH LOCAL CHECK OPTION;

CREATE OR REPLACE VIEW justobox.setup_identity AS
SELECT id, tenant_id, account_id, method, subject FROM justobox.auth_identities
WHERE tenant_id = 1 AND account_id = 1 AND method = 'password'
  AND subject = (SELECT address FROM justobox.setup_account)
WITH LOCAL CHECK OPTION;

CREATE OR REPLACE VIEW justobox.setup_credential AS
SELECT identity_id, password_hash FROM justobox.password_credentials
WHERE identity_id = (SELECT id FROM justobox.setup_identity)
WITH LOCAL CHECK OPTION;

REVOKE ALL ON justobox.setup_claim, justobox.setup_account,
    justobox.setup_identity, justobox.setup_credential FROM PUBLIC;
GRANT INSERT ON justobox.setup_claim TO justobox_runtime;
GRANT INSERT ON justobox.setup_account, justobox.setup_credential TO justobox_runtime;
GRANT INSERT (tenant_id, account_id, method, subject), SELECT (id)
    ON justobox.setup_identity TO justobox_runtime;

INSERT INTO justobox.schema_version (version) VALUES (8) ON CONFLICT DO NOTHING;
