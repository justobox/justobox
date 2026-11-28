ALTER TABLE justobox.outbound_queue ADD COLUMN IF NOT EXISTS completed_at timestamptz;
CREATE INDEX IF NOT EXISTS outbound_pending ON justobox.outbound_queue(tenant_id,account_id,id) WHERE completed_at IS NULL;
CREATE INDEX IF NOT EXISTS outbound_terminal_cleanup ON justobox.outbound_queue(tenant_id,account_id,completed_at,id) WHERE completed_at IS NOT NULL;
ALTER POLICY outbound_scope ON justobox.outbound_queue TO justobox_runtime,justobox_migrator;

CREATE TABLE IF NOT EXISTS justobox.outbound_deliveries (
    queue_id bigint NOT NULL REFERENCES justobox.outbound_queue(id) ON DELETE CASCADE,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    recipient text NOT NULL,
    status text NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','delivered','failed','cancelled')),
    attempts integer NOT NULL DEFAULT 0 CHECK(attempts BETWEEN 0 AND 32),
    next_attempt_at timestamptz NOT NULL DEFAULT now(),
    last_code integer CHECK(last_code BETWEEN 200 AND 599),
    PRIMARY KEY(queue_id,recipient)
);
ALTER TABLE justobox.outbound_deliveries ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.outbound_deliveries FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS delivery_scope ON justobox.outbound_deliveries;
CREATE POLICY delivery_scope ON justobox.outbound_deliveries TO justobox_runtime,justobox_migrator
USING(tenant_id=NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
  AND account_id=NULLIF(current_setting('justobox.account_id',true),'')::bigint)
WITH CHECK(tenant_id=NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
  AND account_id=NULLIF(current_setting('justobox.account_id',true),'')::bigint);
REVOKE SELECT ON justobox.outbound_deliveries FROM justobox_runtime;
GRANT SELECT(queue_id,tenant_id,account_id,recipient,status,attempts,next_attempt_at,last_code)
ON justobox.outbound_deliveries TO justobox_runtime;

INSERT INTO justobox.schema_version(version) VALUES(6) ON CONFLICT DO NOTHING;
