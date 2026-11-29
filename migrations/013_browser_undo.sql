ALTER TABLE justobox.outbound_queue ALTER COLUMN created_at SET DEFAULT clock_timestamp();

-- The migrator binds the defaults from Rust. Runtime policies may read them.
CREATE TABLE IF NOT EXISTS justobox.outbound_policy (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    undo_seconds integer NOT NULL CHECK (undo_seconds > 0),
    sent_retention_days integer NOT NULL CHECK (sent_retention_days > 0)
);
GRANT SELECT ON justobox.outbound_policy TO justobox_runtime;

-- A durable request gives the browser one append-only operation. Worker
-- permissions for delivery attempts and scheduling stay in migration 007.
CREATE TABLE IF NOT EXISTS justobox.browser_undo_requests (
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    send_id bigint PRIMARY KEY,
    FOREIGN KEY (tenant_id,account_id,send_id)
        REFERENCES justobox.sent_messages(tenant_id,account_id,id) ON DELETE CASCADE
);
ALTER TABLE justobox.browser_undo_requests ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.browser_undo_requests FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS browser_undo_read ON justobox.browser_undo_requests;
CREATE POLICY browser_undo_read ON justobox.browser_undo_requests FOR SELECT TO justobox_runtime
USING (tenant_id=NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
   AND account_id=NULLIF(current_setting('justobox.account_id',true),'')::bigint);
DROP POLICY IF EXISTS browser_undo_insert ON justobox.browser_undo_requests;
CREATE POLICY browser_undo_insert ON justobox.browser_undo_requests FOR INSERT TO justobox_runtime
WITH CHECK (EXISTS (
    SELECT 1 FROM justobox.browser_submission_identity(current_setting('justobox.undo_session',true)) i
    WHERE i.tenant_id=browser_undo_requests.tenant_id AND i.account_id=browser_undo_requests.account_id
) AND EXISTS (
    SELECT 1 FROM justobox.sent_messages m
    JOIN justobox.outbound_queue q ON q.id=m.queue_id
    CROSS JOIN justobox.outbound_policy p
    WHERE m.id=browser_undo_requests.send_id
      AND m.tenant_id=browser_undo_requests.tenant_id AND m.account_id=browser_undo_requests.account_id
      AND q.completed_at IS NULL
      AND statement_timestamp()<q.created_at+make_interval(secs=>p.undo_seconds)
));
GRANT SELECT,INSERT ON justobox.browser_undo_requests TO justobox_runtime;

ALTER POLICY sent_expired_delete ON justobox.sent_messages
USING (
    created_at < now()-make_interval(days=>(SELECT sent_retention_days FROM justobox.outbound_policy))
    AND NOT EXISTS (
        SELECT 1 FROM justobox.browser_undo_requests u
        JOIN justobox.outbound_queue q ON q.id=sent_messages.queue_id
        WHERE u.send_id=sent_messages.id AND q.completed_at IS NULL
    )
);

INSERT INTO justobox.schema_version(version) VALUES(13) ON CONFLICT DO NOTHING;
