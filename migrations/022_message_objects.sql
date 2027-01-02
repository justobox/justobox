-- Exact original MIME can live in object storage after durable SMTP acceptance.
ALTER TABLE justobox.messages ALTER COLUMN raw_message DROP NOT NULL;
ALTER TABLE justobox.messages ADD COLUMN IF NOT EXISTS archive_pending boolean NOT NULL DEFAULT false;
ALTER TABLE justobox.messages ADD COLUMN IF NOT EXISTS archive_retry_at timestamptz;
ALTER TABLE justobox.messages ADD COLUMN IF NOT EXISTS object_digest bytea;
ALTER TABLE justobox.messages ADD COLUMN IF NOT EXISTS object_size integer;
ALTER TABLE justobox.messages DROP CONSTRAINT IF EXISTS messages_payload_location;
ALTER TABLE justobox.messages ADD CONSTRAINT messages_payload_location CHECK (
    (raw_message IS NOT NULL AND object_digest IS NULL AND object_size IS NULL
        AND (NOT archive_pending OR octet_length(raw_message) <= 35000000))
    OR (raw_message IS NULL AND object_digest IS NOT NULL AND octet_length(object_digest) = 32
        AND object_size IS NOT NULL AND object_size BETWEEN 1 AND 35000000 AND NOT archive_pending)
);
CREATE INDEX IF NOT EXISTS messages_pending_archive
    ON justobox.messages (tenant_id, account_id, id) WHERE archive_pending;

-- A transition needs UPDATE access, but mailbox contents must remain immutable.
-- A trigger checks the old bytes against the new reference without granting
-- application code a way to rewrite an already accepted message.
CREATE OR REPLACE FUNCTION justobox.guard_message_archive()
RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog AS $fn$
BEGIN
    IF NOT OLD.archive_pending OR NEW.archive_pending OR NEW.raw_message IS NOT NULL
        OR NEW.object_size IS DISTINCT FROM octet_length(OLD.raw_message)
        OR NEW.object_digest IS DISTINCT FROM sha256(OLD.raw_message)
    THEN
        RAISE EXCEPTION 'invalid message archive transition';
    END IF;
    RETURN NEW;
END;
$fn$;
DROP TRIGGER IF EXISTS guard_message_archive ON justobox.messages;
CREATE TRIGGER guard_message_archive
    BEFORE UPDATE OF raw_message, object_size, object_digest, archive_pending ON justobox.messages
    FOR EACH ROW EXECUTE FUNCTION justobox.guard_message_archive();
GRANT UPDATE (raw_message, archive_pending, archive_retry_at, object_digest, object_size)
    ON justobox.messages TO justobox_runtime;

-- Cross-account discovery exposes only account IDs with due work. The runtime
-- still needs to scope each payload operation to a single account under RLS.
DROP POLICY IF EXISTS message_archive_discovery ON justobox.messages;
CREATE POLICY message_archive_discovery ON justobox.messages FOR SELECT TO justobox_migrator
USING (archive_pending);
DROP POLICY IF EXISTS attachment_expiry_discovery ON justobox.attachment_uploads;
CREATE POLICY attachment_expiry_discovery ON justobox.attachment_uploads FOR SELECT TO justobox_migrator
USING (expires_at < statement_timestamp());
CREATE OR REPLACE FUNCTION justobox.attachment_maintenance_accounts(
    after_tenant bigint, after_account bigint, batch_size bigint, grace_seconds double precision
)
RETURNS TABLE (tenant_id bigint, account_id bigint)
LANGUAGE sql SECURITY DEFINER STABLE SET search_path = pg_catalog AS $fn$
    SELECT m.tenant_id, m.account_id FROM justobox.messages m
      WHERE m.archive_pending AND (m.tenant_id, m.account_id) > (after_tenant, after_account)
      AND (m.archive_retry_at IS NULL OR m.archive_retry_at <= statement_timestamp())
    UNION
    SELECT a.tenant_id, a.account_id FROM justobox.attachment_uploads a
      WHERE (a.tenant_id, a.account_id) > (after_tenant, after_account)
      AND a.expires_at < statement_timestamp() - make_interval(secs => grace_seconds)
      AND (a.retained_until IS NULL OR a.retained_until < statement_timestamp())
      AND (a.cleanup_retry_at IS NULL OR a.cleanup_retry_at <= statement_timestamp())
    ORDER BY 1, 2 LIMIT greatest(0, least(batch_size, 100));
$fn$;
REVOKE ALL ON FUNCTION justobox.attachment_maintenance_accounts(bigint, bigint, bigint, double precision) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.attachment_maintenance_accounts(bigint, bigint, bigint, double precision) TO justobox_runtime;

-- Browser attachment sends use the same bounded MIME size as the inbox reader.
ALTER TABLE justobox.sent_messages DROP CONSTRAINT IF EXISTS sent_messages_raw_message_check;
ALTER TABLE justobox.sent_messages ADD CONSTRAINT sent_messages_raw_message_check
    CHECK (octet_length(raw_message) BETWEEN 1 AND 35000000);

ALTER TABLE justobox.messages DROP CONSTRAINT IF EXISTS messages_raw_message_check;
ALTER TABLE justobox.messages ADD CONSTRAINT messages_raw_message_check
    CHECK (octet_length(raw_message) BETWEEN 1 AND 35000000);
ALTER TABLE justobox.outbound_queue DROP CONSTRAINT IF EXISTS outbound_queue_raw_message_check;
ALTER TABLE justobox.outbound_queue ADD CONSTRAINT outbound_queue_raw_message_check
    CHECK (octet_length(raw_message) BETWEEN 1 AND 35000000);

INSERT INTO justobox.schema_version(version) VALUES(22) ON CONFLICT DO NOTHING;
