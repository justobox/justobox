-- A session can authorize cancellation of one Sent entry. The protected
-- grant cannot be forged through caller-controlled tenant/account settings.
-- Only this credential and row-policy boundary needs SECURITY DEFINER.
CREATE TABLE IF NOT EXISTS justobox.browser_undo_grants (
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    transaction_id xid8 NOT NULL,
    send_id bigint NOT NULL,
    requested_at timestamptz NOT NULL,
    PRIMARY KEY (tenant_id, account_id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES justobox.accounts ON DELETE CASCADE
);
REVOKE ALL ON justobox.browser_undo_grants FROM PUBLIC,justobox_runtime;

CREATE OR REPLACE FUNCTION justobox.browser_undo_authorize(token text, send bigint)
RETURNS TABLE(tenant_id bigint, account_id bigint, address text)
LANGUAGE sql SECURITY DEFINER SET search_path=pg_catalog AS $fn$
    WITH identity AS MATERIALIZED (
        SELECT i.tenant_id,i.account_id,i.address
        FROM justobox.browser_submission_identity(token) i
    ), grant_row AS (
        INSERT INTO justobox.browser_undo_grants AS g(tenant_id,account_id,transaction_id,send_id,requested_at)
        SELECT i.tenant_id,i.account_id,pg_current_xact_id(),send,statement_timestamp() FROM identity i
        ON CONFLICT ON CONSTRAINT browser_undo_grants_pkey
        DO UPDATE SET transaction_id=excluded.transaction_id,send_id=excluded.send_id,
                      requested_at=excluded.requested_at
        RETURNING g.tenant_id,g.account_id
    )
    SELECT i.tenant_id,i.account_id,i.address FROM identity i JOIN grant_row g USING(tenant_id,account_id)
$fn$;

CREATE OR REPLACE FUNCTION justobox.browser_undo_allowed(tenant bigint, account bigint, send bigint, deadline timestamptz)
RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog AS $fn$
    SELECT EXISTS (
        SELECT 1 FROM justobox.browser_undo_grants g
        WHERE g.tenant_id=tenant AND g.account_id=account AND g.send_id=send
          AND g.transaction_id=pg_current_xact_id_if_assigned() AND g.requested_at<deadline
    )
$fn$;
REVOKE ALL ON FUNCTION justobox.browser_undo_authorize(text,bigint),
    justobox.browser_undo_allowed(bigint,bigint,bigint,timestamptz) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.browser_undo_authorize(text,bigint),
    justobox.browser_undo_allowed(bigint,bigint,bigint,timestamptz) TO justobox_runtime;

CREATE OR REPLACE FUNCTION justobox.outbound_undo_deadline(queued_at timestamptz)
RETURNS timestamptz LANGUAGE sql STABLE SET search_path=pg_catalog AS $fn$
    SELECT queued_at+interval '10 seconds'
$fn$;
REVOKE ALL ON FUNCTION justobox.outbound_undo_deadline(timestamptz) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.outbound_undo_deadline(timestamptz) TO justobox_runtime;

ALTER TABLE justobox.outbound_queue ALTER COLUMN created_at SET DEFAULT clock_timestamp();

DROP POLICY IF EXISTS browser_undo_complete ON justobox.outbound_queue;
CREATE POLICY browser_undo_complete ON justobox.outbound_queue FOR UPDATE TO justobox_runtime
USING (completed_at IS NULL AND EXISTS (
    SELECT 1 FROM justobox.sent_messages m WHERE m.queue_id=outbound_queue.id
      AND justobox.browser_undo_allowed(m.tenant_id,m.account_id,m.id,justobox.outbound_undo_deadline(outbound_queue.created_at))
))
WITH CHECK (
    completed_at=now() AND EXISTS (
        SELECT 1 FROM justobox.sent_messages m WHERE m.queue_id=outbound_queue.id
          AND justobox.browser_undo_allowed(m.tenant_id,m.account_id,m.id,justobox.outbound_undo_deadline(outbound_queue.created_at))
    ) AND NOT EXISTS (
        SELECT 1 FROM unnest(recipients) AS r(address)
        WHERE NOT EXISTS (
            SELECT 1 FROM justobox.outbound_deliveries d
            WHERE d.queue_id=outbound_queue.id AND d.recipient=r.address AND d.status<>'pending'
        )
    )
);

DROP POLICY IF EXISTS browser_undo_initialize ON justobox.outbound_deliveries;
CREATE POLICY browser_undo_initialize ON justobox.outbound_deliveries FOR INSERT TO justobox_runtime
WITH CHECK (EXISTS (
    SELECT 1 FROM justobox.outbound_queue q JOIN justobox.sent_messages m ON m.queue_id=q.id
    WHERE q.id=outbound_deliveries.queue_id AND q.tenant_id=outbound_deliveries.tenant_id
      AND q.account_id=outbound_deliveries.account_id AND q.completed_at IS NULL
      AND recipient=ANY(q.recipients)
      AND justobox.browser_undo_allowed(m.tenant_id,m.account_id,m.id,justobox.outbound_undo_deadline(q.created_at))
));

DROP POLICY IF EXISTS browser_undo_delivery ON justobox.outbound_deliveries;
CREATE POLICY browser_undo_delivery ON justobox.outbound_deliveries FOR UPDATE TO justobox_runtime
USING (status='pending' AND EXISTS (
    SELECT 1 FROM justobox.sent_messages m JOIN justobox.outbound_queue q ON q.id=m.queue_id
    WHERE q.id=outbound_deliveries.queue_id AND q.completed_at IS NULL
      AND justobox.browser_undo_allowed(m.tenant_id,m.account_id,m.id,justobox.outbound_undo_deadline(q.created_at))
))
WITH CHECK (status='cancelled' AND EXISTS (
    SELECT 1 FROM justobox.sent_messages m JOIN justobox.outbound_queue q ON q.id=m.queue_id
    WHERE q.id=outbound_deliveries.queue_id AND q.completed_at IS NULL
      AND justobox.browser_undo_allowed(m.tenant_id,m.account_id,m.id,justobox.outbound_undo_deadline(q.created_at))
));

ALTER POLICY sent_relay_write ON justobox.sent_recipients
USING (kind='remote' AND status='pending' AND (
    justobox.outbound_write_allowed(tenant_id,account_id)
    OR EXISTS (
        SELECT 1 FROM justobox.sent_messages m JOIN justobox.outbound_queue q ON q.id=m.queue_id
        WHERE m.id=sent_recipients.send_id AND q.completed_at IS NULL
          AND justobox.browser_undo_allowed(m.tenant_id,m.account_id,m.id,justobox.outbound_undo_deadline(q.created_at))
    )
))
WITH CHECK (kind='remote' AND (
    justobox.outbound_write_allowed(tenant_id,account_id)
    OR (status='cancelled' AND EXISTS (
        SELECT 1 FROM justobox.sent_messages m JOIN justobox.outbound_queue q ON q.id=m.queue_id
        WHERE m.id=sent_recipients.send_id AND q.completed_at IS NULL
          AND justobox.browser_undo_allowed(m.tenant_id,m.account_id,m.id,justobox.outbound_undo_deadline(q.created_at))
    ))
));

-- Column grants are shared by the worker and browser runtime. A row policy
-- can constrain the new status, but only a trigger can compare worker fields
-- to their previous values without introducing a separate database role.
CREATE OR REPLACE FUNCTION justobox.preserve_outbound_attempt()
RETURNS trigger LANGUAGE plpgsql SET search_path=pg_catalog AS $fn$
BEGIN
    IF current_user <> 'justobox_runtime'
       OR justobox.outbound_write_allowed(OLD.tenant_id,OLD.account_id) THEN
        RETURN NEW;
    END IF;

    IF NEW.attempts IS DISTINCT FROM OLD.attempts OR NEW.last_code IS DISTINCT FROM OLD.last_code THEN
        RAISE EXCEPTION 'Only the dispatch worker may change attempt evidence' USING ERRCODE='42501';
    END IF;
    IF TG_TABLE_NAME = 'outbound_deliveries' THEN
        IF NEW.next_attempt_at IS DISTINCT FROM OLD.next_attempt_at THEN
            RAISE EXCEPTION 'Only the dispatch worker may change the retry schedule' USING ERRCODE='42501';
        END IF;
    ELSIF NEW.updated_at IS DISTINCT FROM now() THEN
        RAISE EXCEPTION 'Cancellation must record the current transaction time' USING ERRCODE='42501';
    END IF;
    RETURN NEW;
END
$fn$;
REVOKE ALL ON FUNCTION justobox.preserve_outbound_attempt() FROM PUBLIC;
DROP TRIGGER IF EXISTS preserve_outbound_attempt ON justobox.outbound_deliveries;
CREATE TRIGGER preserve_outbound_attempt BEFORE UPDATE ON justobox.outbound_deliveries
FOR EACH ROW EXECUTE FUNCTION justobox.preserve_outbound_attempt();
DROP TRIGGER IF EXISTS preserve_outbound_attempt ON justobox.sent_recipients;
CREATE TRIGGER preserve_outbound_attempt BEFORE UPDATE ON justobox.sent_recipients
FOR EACH ROW EXECUTE FUNCTION justobox.preserve_outbound_attempt();

INSERT INTO justobox.schema_version(version) VALUES(13) ON CONFLICT DO NOTHING;
