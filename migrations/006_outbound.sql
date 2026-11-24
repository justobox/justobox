ALTER TABLE julim.outbound_queue ADD COLUMN IF NOT EXISTS completed_at timestamptz;
CREATE INDEX IF NOT EXISTS outbound_pending ON julim.outbound_queue(tenant_id,account_id,id) WHERE completed_at IS NULL;
CREATE INDEX IF NOT EXISTS outbound_terminal_cleanup ON julim.outbound_queue(tenant_id,account_id,completed_at,id) WHERE completed_at IS NOT NULL;
ALTER POLICY outbound_scope ON julim.outbound_queue TO julim_runtime,julim_migrator;

CREATE TABLE IF NOT EXISTS julim.outbound_deliveries (
    queue_id bigint NOT NULL REFERENCES julim.outbound_queue(id) ON DELETE CASCADE,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    recipient text NOT NULL,
    status text NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','delivered','failed','cancelled')),
    attempts integer NOT NULL DEFAULT 0 CHECK(attempts BETWEEN 0 AND 32),
    next_attempt_at timestamptz NOT NULL DEFAULT now(),
    last_code integer CHECK(last_code BETWEEN 200 AND 599),
    claim_transaction xid8,
    claim_token bytea,
    PRIMARY KEY(queue_id,recipient)
);
ALTER TABLE julim.outbound_deliveries ENABLE ROW LEVEL SECURITY;
ALTER TABLE julim.outbound_deliveries FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS delivery_scope ON julim.outbound_deliveries;
CREATE POLICY delivery_scope ON julim.outbound_deliveries TO julim_runtime,julim_migrator
USING(tenant_id=NULLIF(current_setting('julim.tenant_id',true),'')::bigint
  AND account_id=NULLIF(current_setting('julim.account_id',true),'')::bigint)
WITH CHECK(tenant_id=NULLIF(current_setting('julim.tenant_id',true),'')::bigint
  AND account_id=NULLIF(current_setting('julim.account_id',true),'')::bigint);
-- Runtime may inspect outcomes, but cannot read or forge transaction claim proofs.
REVOKE SELECT ON julim.outbound_deliveries FROM julim_runtime;
GRANT SELECT(queue_id,tenant_id,account_id,recipient,status,attempts,next_attempt_at,last_code)
ON julim.outbound_deliveries TO julim_runtime;

CREATE OR REPLACE FUNCTION julim.outbound_authorize(token text,sender_address text)
RETURNS void LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog AS $function$
DECLARE identity record;
BEGIN
    SELECT * INTO identity FROM julim.submission_identity(token,sender_address);
    IF NOT FOUND THEN RAISE EXCEPTION 'outbound authorization unavailable'; END IF;
    PERFORM set_config('julim.tenant_id',identity.tenant_id::text,true),
            set_config('julim.account_id',identity.account_id::text,true);
END
$function$;
REVOKE ALL ON FUNCTION julim.outbound_authorize(text,text) FROM PUBLIC;

-- The caller keeps this transaction open through SMTP and finish. Account/token
-- locks serialize suspension/revocation, submissions and competing workers.
CREATE OR REPLACE FUNCTION julim.outbound_next(token text, sender_address text)
RETURNS TABLE(queue_id bigint,recipient text,raw_message bytea,expired boolean,hosted boolean)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog AS $function$
DECLARE candidate record;
BEGIN
    PERFORM julim.outbound_authorize(token,sender_address);
    -- Terminal evidence is retained for seven days; pending mail is never purged.
    DELETE FROM julim.outbound_queue q USING (
        SELECT old.id FROM julim.outbound_queue old WHERE old.completed_at < now()-interval '7 days'
        ORDER BY old.completed_at,old.id LIMIT 10
    ) expired WHERE q.id=expired.id;
    INSERT INTO julim.outbound_deliveries(queue_id,tenant_id,account_id,recipient)
    SELECT q.id,q.tenant_id,q.account_id,r.address FROM julim.outbound_queue q,
           LATERAL unnest(q.recipients) r(address) WHERE q.completed_at IS NULL
    ON CONFLICT DO NOTHING;
    SELECT d.queue_id,d.recipient INTO candidate
    FROM julim.outbound_deliveries d JOIN julim.outbound_queue q ON q.id=d.queue_id
    WHERE d.status='pending' AND d.next_attempt_at <= now()
      AND q.sender=sender_address AND q.completed_at IS NULL
      AND q.created_at+interval '30 seconds' <= now()
    ORDER BY d.next_attempt_at,q.id,d.recipient LIMIT 1 FOR UPDATE OF d;
    IF NOT FOUND THEN RETURN; END IF;
    UPDATE julim.outbound_deliveries d SET claim_transaction=pg_current_xact_id(),
        claim_token=sha256(convert_to(token,'UTF8'))
    WHERE d.queue_id=candidate.queue_id AND d.recipient=candidate.recipient;
    RETURN QUERY SELECT q.id,d.recipient,q.raw_message,
        q.created_at < now()-interval '48 hours' OR d.attempts >= 32,
        EXISTS(SELECT 1 FROM julim.accounts a
               WHERE lower(split_part(a.address,'@',2))=lower(split_part(d.recipient,'@',2)))
    FROM julim.outbound_deliveries d JOIN julim.outbound_queue q ON q.id=d.queue_id
    WHERE d.queue_id=candidate.queue_id AND d.recipient=candidate.recipient;
END
$function$;
REVOKE ALL ON FUNCTION julim.outbound_next(text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION julim.outbound_next(text,text) TO julim_runtime;

DROP FUNCTION IF EXISTS julim.outbound_finish(bigint,text,text,integer);
CREATE OR REPLACE FUNCTION julim.outbound_finish(token text,sender_address text,message_id bigint,target text,result text,code integer)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog AS $function$
DECLARE identity record;
BEGIN
    -- The private same-transaction proof below requires next() to have validated
    -- this exact token while unexpired, retaining account/token row locks. Do not
    -- discard known relay acceptance solely because time passed during SMTP.
    SELECT a.tenant_id,a.account_id INTO identity
    FROM julim.access_tokens t JOIN julim.accounts a USING(tenant_id,account_id)
    WHERE t.token_hash=sha256(convert_to(token,'UTF8')) AND NOT t.revoked
      AND a.active AND a.address=sender_address;
    IF NOT FOUND THEN RETURN false; END IF;
    PERFORM set_config('julim.tenant_id',identity.tenant_id::text,true),
            set_config('julim.account_id',identity.account_id::text,true);
    IF result NOT IN ('pending','delivered','failed') THEN RAISE EXCEPTION 'invalid delivery result'; END IF;
    UPDATE julim.outbound_deliveries d SET
        status=CASE WHEN result='pending' AND (d.attempts>=31 OR q.created_at+interval '48 hours'<=now()) THEN 'failed' ELSE result END,
        attempts=least(32,d.attempts+1),last_code=code,claim_transaction=NULL,claim_token=NULL,
        next_attempt_at=least(q.created_at+interval '48 hours',now()+make_interval(secs=>least(21600,60*power(2,least(d.attempts,9)))::integer))
    FROM julim.outbound_queue q
    WHERE d.queue_id=message_id AND q.id=d.queue_id AND d.recipient=target AND d.status='pending'
      AND q.sender=sender_address AND d.claim_transaction=pg_current_xact_id()
      AND d.claim_token=sha256(convert_to(token,'UTF8'));
    IF NOT FOUND THEN RETURN false; END IF;
    UPDATE julim.outbound_queue q SET completed_at=now() WHERE q.id=message_id
      AND NOT EXISTS(SELECT 1 FROM julim.outbound_deliveries d WHERE d.queue_id=q.id AND d.status='pending');
    RETURN true;
END
$function$;
REVOKE ALL ON FUNCTION julim.outbound_finish(text,text,bigint,text,text,integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION julim.outbound_finish(text,text,bigint,text,text,integer) TO julim_runtime;

CREATE OR REPLACE FUNCTION julim.outbound_cancel(token text,sender_address text,message_id bigint)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog AS $function$
BEGIN
    PERFORM julim.outbound_authorize(token,sender_address);
    PERFORM 1 FROM julim.outbound_queue q WHERE q.id=message_id AND q.sender=sender_address
        AND q.completed_at IS NULL FOR UPDATE;
    IF NOT FOUND THEN RETURN false; END IF;
    INSERT INTO julim.outbound_deliveries(queue_id,tenant_id,account_id,recipient,status)
    SELECT q.id,q.tenant_id,q.account_id,r.address,'cancelled' FROM julim.outbound_queue q,
        LATERAL unnest(q.recipients) r(address) WHERE q.id=message_id
    ON CONFLICT DO NOTHING;
    UPDATE julim.outbound_deliveries SET status='cancelled',claim_transaction=NULL,claim_token=NULL
    WHERE queue_id=message_id AND status='pending';
    UPDATE julim.outbound_queue SET completed_at=now() WHERE id=message_id;
    RETURN true;
END
$function$;
REVOKE ALL ON FUNCTION julim.outbound_cancel(text,text,bigint) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION julim.outbound_cancel(text,text,bigint) TO julim_runtime;
INSERT INTO julim.schema_version(version) VALUES(6) ON CONFLICT DO NOTHING;
