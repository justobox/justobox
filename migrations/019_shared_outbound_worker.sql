-- Only the schema owner can discover queued accounts across tenant boundaries.
-- Keep discovery and the transaction grant together so the worker cannot choose
-- arbitrary accounts or forge scope using session settings.
DROP POLICY IF EXISTS worker_discovery ON justobox.outbound_queue;
CREATE POLICY worker_discovery ON justobox.outbound_queue FOR SELECT TO justobox_migrator USING (true);
DROP POLICY IF EXISTS worker_delivery_discovery ON justobox.outbound_deliveries;
CREATE POLICY worker_delivery_discovery ON justobox.outbound_deliveries FOR SELECT TO justobox_migrator USING (true);

DROP POLICY IF EXISTS worker_poll_discovery ON justobox.outbound_worker_activity;
CREATE POLICY worker_poll_discovery ON justobox.outbound_worker_activity FOR SELECT TO justobox_migrator USING (true);

CREATE OR REPLACE FUNCTION justobox.outbound_worker_scope(sending_domain text, poll_interval_seconds integer)
RETURNS text LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $function$
    WITH candidate AS (
        SELECT a.tenant_id, a.account_id, a.address
        FROM justobox.accounts a
        LEFT JOIN justobox.outbound_worker_activity activity USING (tenant_id, account_id)
        CROSS JOIN LATERAL (
            SELECT min(q.id) AS first_id
            FROM justobox.outbound_queue q
            CROSS JOIN justobox.outbound_policy p
            WHERE q.tenant_id = a.tenant_id AND q.account_id = a.account_id
              AND q.sender = a.address AND q.completed_at IS NULL
              AND q.created_at + make_interval(secs => p.undo_seconds) <= statement_timestamp()
              AND (
                  NOT EXISTS (SELECT 1 FROM justobox.outbound_deliveries d WHERE d.queue_id = q.id)
                  OR EXISTS (SELECT 1 FROM justobox.outbound_deliveries d WHERE d.queue_id = q.id
                             AND d.status = 'pending' AND d.next_attempt_at <= now())
              )
        ) due
        WHERE a.active AND lower(split_part(a.address, '@', 2)) = lower(sending_domain)
          AND (due.first_id IS NOT NULL OR activity.polled_at IS NULL
               OR activity.polled_at <= now() - make_interval(secs => poll_interval_seconds))
        ORDER BY (activity.polled_at IS NULL
                  OR activity.polled_at <= now() - make_interval(secs => poll_interval_seconds)) DESC,
                 due.first_id NULLS LAST, activity.polled_at NULLS FIRST, a.tenant_id, a.account_id
        LIMIT 1 FOR UPDATE OF a SKIP LOCKED
    ), granted AS (
        INSERT INTO justobox.outbound_write_grants(tenant_id, account_id, transaction_id)
        SELECT tenant_id, account_id, pg_current_xact_id() FROM candidate
        ON CONFLICT(tenant_id, account_id) DO UPDATE SET transaction_id = excluded.transaction_id
        RETURNING tenant_id, account_id
    )
    SELECT c.address FROM candidate c JOIN granted g USING (tenant_id, account_id)
    WHERE set_config('justobox.tenant_id', g.tenant_id::text, true) IS NOT NULL
      AND set_config('justobox.account_id', g.account_id::text, true) IS NOT NULL;
$function$;
REVOKE ALL ON FUNCTION justobox.outbound_worker_scope(text,integer) FROM PUBLIC;

-- Expose only the hosted-domain predicate needed to prevent external delivery
-- to an address at a domain served locally.
CREATE OR REPLACE FUNCTION justobox.outbound_domain_is_hosted(recipient text)
RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $function$
    SELECT EXISTS (SELECT 1 FROM justobox.accounts a
                   WHERE lower(split_part(a.address, '@', 2)) = lower(split_part(recipient, '@', 2)));
$function$;
REVOKE ALL ON FUNCTION justobox.outbound_domain_is_hosted(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.outbound_domain_is_hosted(text) TO justobox_runtime;

DO $permissions$
BEGIN
    IF to_regrole('justobox_outbound_worker') IS NULL THEN
        RETURN;
    END IF;
    GRANT USAGE ON SCHEMA justobox TO justobox_outbound_worker;
    GRANT EXECUTE ON FUNCTION justobox.outbound_worker_scope(text,integer),
        justobox.outbound_domain_is_hosted(text),
        justobox.outbound_write_allowed(bigint,bigint) TO justobox_outbound_worker;

    GRANT SELECT, UPDATE(completed_at), DELETE ON justobox.outbound_queue TO justobox_outbound_worker;
    GRANT SELECT, INSERT(queue_id,tenant_id,account_id,recipient),
        UPDATE(status,attempts,next_attempt_at,last_code) ON justobox.outbound_deliveries TO justobox_outbound_worker;
    GRANT SELECT(id,tenant_id,account_id,queue_id,created_at), DELETE
        ON justobox.sent_messages TO justobox_outbound_worker;
    GRANT SELECT(tenant_id,account_id,send_id,recipient,kind,status,attempts),
        UPDATE(status,attempts,last_code,updated_at) ON justobox.sent_recipients TO justobox_outbound_worker;
    GRANT SELECT ON justobox.browser_undo_requests, justobox.outbound_policy TO justobox_outbound_worker;
    GRANT SELECT, INSERT, UPDATE(polled_at) ON justobox.outbound_worker_activity TO justobox_outbound_worker;

    ALTER POLICY outbound_read ON justobox.outbound_queue TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY outbound_complete ON justobox.outbound_queue TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY outbound_cleanup ON justobox.outbound_queue TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY delivery_read ON justobox.outbound_deliveries TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY delivery_initialize ON justobox.outbound_deliveries TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY delivery_record ON justobox.outbound_deliveries TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY sent_scope ON justobox.sent_messages TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY sent_expired_delete ON justobox.sent_messages TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY sent_recipient_scope ON justobox.sent_recipients TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY sent_relay_write ON justobox.sent_recipients TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY browser_undo_read ON justobox.browser_undo_requests TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY worker_activity_read ON justobox.outbound_worker_activity TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY worker_activity_insert ON justobox.outbound_worker_activity TO justobox_runtime, justobox_outbound_worker;
    ALTER POLICY worker_activity_update ON justobox.outbound_worker_activity TO justobox_runtime, justobox_outbound_worker;

    -- The worker must hold a protected transaction grant even for reads.
    DROP POLICY IF EXISTS worker_queue_grant ON justobox.outbound_queue;
    CREATE POLICY worker_queue_grant ON justobox.outbound_queue AS RESTRICTIVE
        TO justobox_outbound_worker USING (justobox.outbound_write_allowed(tenant_id, account_id));
    DROP POLICY IF EXISTS worker_delivery_grant ON justobox.outbound_deliveries;
    CREATE POLICY worker_delivery_grant ON justobox.outbound_deliveries AS RESTRICTIVE
        TO justobox_outbound_worker USING (justobox.outbound_write_allowed(tenant_id, account_id));
    DROP POLICY IF EXISTS worker_sent_grant ON justobox.sent_messages;
    CREATE POLICY worker_sent_grant ON justobox.sent_messages AS RESTRICTIVE
        TO justobox_outbound_worker USING (justobox.outbound_write_allowed(tenant_id, account_id));
    DROP POLICY IF EXISTS worker_sent_recipient_grant ON justobox.sent_recipients;
    CREATE POLICY worker_sent_recipient_grant ON justobox.sent_recipients AS RESTRICTIVE
        TO justobox_outbound_worker USING (justobox.outbound_write_allowed(tenant_id, account_id));
    DROP POLICY IF EXISTS worker_undo_grant ON justobox.browser_undo_requests;
    CREATE POLICY worker_undo_grant ON justobox.browser_undo_requests AS RESTRICTIVE
        TO justobox_outbound_worker USING (justobox.outbound_write_allowed(tenant_id, account_id));
    DROP POLICY IF EXISTS worker_poll_grant ON justobox.outbound_worker_activity;
    CREATE POLICY worker_poll_grant ON justobox.outbound_worker_activity AS RESTRICTIVE
        TO justobox_outbound_worker USING (justobox.outbound_write_allowed(tenant_id, account_id));
END
$permissions$;

INSERT INTO justobox.schema_version(version) VALUES(19) ON CONFLICT DO NOTHING;
