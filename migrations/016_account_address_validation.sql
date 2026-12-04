-- Rust validates mailbox addresses before first-run registration.
ALTER TABLE justobox.accounts DROP CONSTRAINT IF EXISTS accounts_address_check;

INSERT INTO justobox.schema_version (version) VALUES (16) ON CONFLICT DO NOTHING;
