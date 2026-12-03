DROP FUNCTION IF EXISTS justobox.outbound_maintain(text,text);
DROP FUNCTION IF EXISTS justobox.outbound_next(text,text);
DROP FUNCTION IF EXISTS justobox.outbound_finish(bigint,text,text,integer);
DROP FUNCTION IF EXISTS justobox.outbound_finish(text,text,bigint,text,text,integer);
DROP FUNCTION IF EXISTS justobox.outbound_finish(text,text,bigint,text,text,integer,double precision);
DROP FUNCTION IF EXISTS justobox.outbound_cancel(text,text,bigint);
DROP FUNCTION IF EXISTS justobox.outbound_authorize(text,text);

ALTER TABLE justobox.outbound_deliveries DROP COLUMN IF EXISTS claim_transaction,
    DROP COLUMN IF EXISTS claim_token;

-- Save the authorized transaction outside caller-writable settings. The account
-- row lock held by submission_identity serializes workers and submissions.
CREATE TABLE IF NOT EXISTS justobox.outbound_write_grants (
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    transaction_id xid8 NOT NULL,
    PRIMARY KEY(tenant_id,account_id),
    FOREIGN KEY(tenant_id,account_id) REFERENCES justobox.accounts ON DELETE CASCADE
);
REVOKE ALL ON justobox.outbound_write_grants FROM PUBLIC,justobox_runtime;

-- Bind the verified sender to a protected transaction grant. Caller-writable
-- settings alone cannot authorize worker writes.
CREATE FUNCTION justobox.outbound_authorize(token text,sender_address text)
RETURNS boolean LANGUAGE sql SECURITY DEFINER SET search_path=pg_catalog AS $function$
    WITH granted AS (
        INSERT INTO justobox.outbound_write_grants(tenant_id,account_id,transaction_id)
        SELECT i.tenant_id,i.account_id,pg_current_xact_id()
        FROM justobox.submission_identity(token,sender_address) i
        ON CONFLICT(tenant_id,account_id) DO UPDATE SET transaction_id=excluded.transaction_id
        RETURNING tenant_id,account_id
    )
    SELECT coalesce((
        SELECT set_config('justobox.tenant_id',g.tenant_id::text,true) IS NOT NULL
           AND set_config('justobox.account_id',g.account_id::text,true) IS NOT NULL
        FROM granted g
    ),false);
$function$;
REVOKE ALL ON FUNCTION justobox.outbound_authorize(text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.outbound_authorize(text,text) TO justobox_runtime;

-- RLS must verify the protected grant on each write, including direct SQL
-- from the runtime role, without granting that role access to the grant table.
CREATE OR REPLACE FUNCTION justobox.outbound_write_allowed(tenant bigint,account bigint)
RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path=pg_catalog AS $function$
    SELECT EXISTS (
        SELECT 1 FROM justobox.outbound_write_grants g
        WHERE g.tenant_id=tenant AND g.account_id=account
          AND g.transaction_id=pg_current_xact_id_if_assigned()
    );
$function$;
REVOKE ALL ON FUNCTION justobox.outbound_write_allowed(bigint,bigint) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION justobox.outbound_write_allowed(bigint,bigint) TO justobox_runtime;

DROP POLICY IF EXISTS outbound_scope ON justobox.outbound_queue;
DROP POLICY IF EXISTS outbound_read ON justobox.outbound_queue;
CREATE POLICY outbound_read ON justobox.outbound_queue FOR SELECT TO justobox_runtime USING (
    tenant_id=NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
    AND account_id=NULLIF(current_setting('justobox.account_id',true),'')::bigint
);
DROP POLICY IF EXISTS outbound_submit ON justobox.outbound_queue;
CREATE POLICY outbound_submit ON justobox.outbound_queue FOR INSERT TO justobox_runtime WITH CHECK (
    tenant_id=NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
    AND account_id=NULLIF(current_setting('justobox.account_id',true),'')::bigint
);
REVOKE INSERT ON justobox.outbound_queue FROM justobox_runtime;
GRANT INSERT(tenant_id,account_id,sender,recipients,raw_message),UPDATE(completed_at),DELETE
    ON justobox.outbound_queue TO justobox_runtime;

DROP POLICY IF EXISTS outbound_complete ON justobox.outbound_queue;
CREATE POLICY outbound_complete ON justobox.outbound_queue FOR UPDATE TO justobox_runtime
USING (completed_at IS NULL AND justobox.outbound_write_allowed(tenant_id,account_id))
WITH CHECK (
    completed_at=now()
    AND justobox.outbound_write_allowed(tenant_id,account_id)
    AND NOT EXISTS (
        SELECT 1 FROM unnest(recipients) AS r(address)
        WHERE NOT EXISTS (
            SELECT 1 FROM justobox.outbound_deliveries d
            WHERE d.queue_id=outbound_queue.id AND d.recipient=r.address AND d.status<>'pending'
        )
    )
);
DROP POLICY IF EXISTS outbound_cleanup ON justobox.outbound_queue;
CREATE POLICY outbound_cleanup ON justobox.outbound_queue FOR DELETE TO justobox_runtime USING (
    completed_at < now()-interval '7 days' AND justobox.outbound_write_allowed(tenant_id,account_id)
);

DROP POLICY IF EXISTS delivery_scope ON justobox.outbound_deliveries;
DROP POLICY IF EXISTS delivery_read ON justobox.outbound_deliveries;
CREATE POLICY delivery_read ON justobox.outbound_deliveries FOR SELECT TO justobox_runtime USING (
    tenant_id=NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
    AND account_id=NULLIF(current_setting('justobox.account_id',true),'')::bigint
);
GRANT INSERT(queue_id,tenant_id,account_id,recipient),UPDATE(status,attempts,next_attempt_at,last_code)
    ON justobox.outbound_deliveries TO justobox_runtime;

DROP POLICY IF EXISTS delivery_initialize ON justobox.outbound_deliveries;
CREATE POLICY delivery_initialize ON justobox.outbound_deliveries FOR INSERT TO justobox_runtime WITH CHECK (
    justobox.outbound_write_allowed(tenant_id,account_id)
    AND EXISTS (
        SELECT 1 FROM justobox.outbound_queue q
        WHERE q.id=queue_id AND q.tenant_id=outbound_deliveries.tenant_id
          AND q.account_id=outbound_deliveries.account_id AND q.completed_at IS NULL
          AND recipient=ANY(q.recipients)
    )
);
DROP POLICY IF EXISTS delivery_record ON justobox.outbound_deliveries;
CREATE POLICY delivery_record ON justobox.outbound_deliveries FOR UPDATE TO justobox_runtime
USING (status='pending' AND justobox.outbound_write_allowed(tenant_id,account_id))
WITH CHECK (
    justobox.outbound_write_allowed(tenant_id,account_id)
    AND (status<>'pending' OR (
        attempts<32 AND next_attempt_at>now() AND next_attempt_at<=now()+interval '6 hours'
        AND EXISTS (
            SELECT 1 FROM justobox.outbound_queue q WHERE q.id=queue_id
              AND extract(epoch FROM next_attempt_at)<=extract(epoch FROM q.created_at)+172800
        )
    ))
);

INSERT INTO justobox.schema_version(version) VALUES(7) ON CONFLICT DO NOTHING;
