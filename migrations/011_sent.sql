-- Sent history is a separate retention boundary from the outbound queue. The
-- sender's copy and per-recipient outcomes here survive the worker's seven-day
-- terminal queue cleanup; queue_id is only a live link and is set null on cleanup.
CREATE TABLE IF NOT EXISTS justobox.sent_messages (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    queue_id bigint REFERENCES justobox.outbound_queue(id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    subject text NOT NULL CHECK (octet_length(subject) <= 1024),
    raw_message bytea NOT NULL CHECK (octet_length(raw_message) BETWEEN 1 AND 196608),
    UNIQUE (tenant_id, account_id, id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES justobox.accounts(tenant_id, account_id)
);
CREATE INDEX IF NOT EXISTS sent_mailbox ON justobox.sent_messages(tenant_id, account_id, id DESC);
CREATE UNIQUE INDEX IF NOT EXISTS sent_queue_link ON justobox.sent_messages(queue_id) WHERE queue_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS sent_retention ON justobox.sent_messages(tenant_id, account_id, created_at, id);
ALTER TABLE justobox.sent_messages ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.sent_messages FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS sent_scope ON justobox.sent_messages;
CREATE POLICY sent_scope ON justobox.sent_messages TO justobox_runtime
USING (tenant_id = NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
   AND account_id = NULLIF(current_setting('justobox.account_id',true),'')::bigint)
WITH CHECK (tenant_id = NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
   AND account_id = NULLIF(current_setting('justobox.account_id',true),'')::bigint);
DROP POLICY IF EXISTS sent_expired_delete ON justobox.sent_messages;
DROP POLICY IF EXISTS sent_queue_owner ON justobox.sent_messages;
CREATE POLICY sent_expired_delete ON justobox.sent_messages AS RESTRICTIVE FOR DELETE TO justobox_runtime
USING (created_at < now()-interval '30 days');
CREATE POLICY sent_queue_owner ON justobox.sent_messages AS RESTRICTIVE FOR INSERT TO justobox_runtime
WITH CHECK (queue_id IS NULL OR EXISTS (
    SELECT 1 FROM justobox.outbound_queue q
    WHERE q.id=sent_messages.queue_id AND q.tenant_id=sent_messages.tenant_id AND q.account_id=sent_messages.account_id
));
GRANT SELECT, INSERT, DELETE ON justobox.sent_messages TO justobox_runtime;
GRANT USAGE ON SEQUENCE justobox.sent_messages_id_seq TO justobox_runtime;

CREATE TABLE IF NOT EXISTS justobox.sent_recipients (
    send_id bigint NOT NULL,
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND 32),
    last_code integer CHECK (last_code BETWEEN 200 AND 599),
    recipient text NOT NULL CHECK (octet_length(recipient) BETWEEN 3 AND 254),
    kind text NOT NULL CHECK (kind IN ('local','remote')),
    status text NOT NULL CHECK (status IN ('delivered','pending','failed','cancelled')),
    PRIMARY KEY (send_id, recipient),
    FOREIGN KEY (tenant_id, account_id, send_id)
        REFERENCES justobox.sent_messages(tenant_id, account_id, id) ON DELETE CASCADE
);
ALTER TABLE justobox.sent_recipients ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.sent_recipients FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS sent_recipient_scope ON justobox.sent_recipients;
CREATE POLICY sent_recipient_scope ON justobox.sent_recipients TO justobox_runtime
USING (tenant_id = NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
   AND account_id = NULLIF(current_setting('justobox.account_id',true),'')::bigint)
WITH CHECK (tenant_id = NULLIF(current_setting('justobox.tenant_id',true),'')::bigint
   AND account_id = NULLIF(current_setting('justobox.account_id',true),'')::bigint);
GRANT SELECT, INSERT, UPDATE(status, attempts, last_code, updated_at) ON justobox.sent_recipients TO justobox_runtime;
DROP POLICY IF EXISTS sent_relay_write ON justobox.sent_recipients;
CREATE POLICY sent_relay_write ON justobox.sent_recipients AS RESTRICTIVE FOR UPDATE TO justobox_runtime
USING (kind = 'remote' AND status = 'pending' AND justobox.outbound_write_allowed(tenant_id,account_id))
WITH CHECK (kind = 'remote' AND justobox.outbound_write_allowed(tenant_id,account_id));

-- Replay of an accepted browser send returns the same Send. Keys expire after
-- seven days, before Sent retention, so the reference stays valid while keyed.
ALTER TABLE justobox.browser_send_keys DROP CONSTRAINT IF EXISTS browser_send_sent_owner;
ALTER TABLE justobox.browser_send_keys
    ADD COLUMN IF NOT EXISTS send_id bigint,
    ADD CONSTRAINT browser_send_sent_owner FOREIGN KEY (tenant_id, account_id, send_id)
        REFERENCES justobox.sent_messages(tenant_id, account_id, id) ON DELETE CASCADE;

CREATE INDEX IF NOT EXISTS browser_send_sent_link
    ON justobox.browser_send_keys(tenant_id, account_id, send_id) WHERE send_id IS NOT NULL;

INSERT INTO justobox.schema_version(version) VALUES(11) ON CONFLICT DO NOTHING;
