CREATE TABLE IF NOT EXISTS justobox.outbound_worker_activity (
    tenant_id bigint NOT NULL,
    account_id bigint NOT NULL,
    polled_at timestamptz NOT NULL,
    PRIMARY KEY (tenant_id, account_id),
    FOREIGN KEY (tenant_id, account_id) REFERENCES justobox.accounts ON DELETE CASCADE
);

ALTER TABLE justobox.outbound_worker_activity ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.outbound_worker_activity FORCE ROW LEVEL SECURITY;

DROP POLICY IF EXISTS worker_activity_read ON justobox.outbound_worker_activity;
CREATE POLICY worker_activity_read ON justobox.outbound_worker_activity
    FOR SELECT TO justobox_runtime USING (
        tenant_id = NULLIF(current_setting('justobox.tenant_id', true), '')::bigint
        AND account_id = NULLIF(current_setting('justobox.account_id', true), '')::bigint
    );

DROP POLICY IF EXISTS worker_activity_insert ON justobox.outbound_worker_activity;
CREATE POLICY worker_activity_insert ON justobox.outbound_worker_activity
    FOR INSERT TO justobox_runtime WITH CHECK (justobox.outbound_write_allowed(tenant_id, account_id));

DROP POLICY IF EXISTS worker_activity_update ON justobox.outbound_worker_activity;
CREATE POLICY worker_activity_update ON justobox.outbound_worker_activity
    FOR UPDATE TO justobox_runtime USING (justobox.outbound_write_allowed(tenant_id, account_id))
    WITH CHECK (justobox.outbound_write_allowed(tenant_id, account_id));

GRANT SELECT, INSERT, UPDATE(polled_at) ON justobox.outbound_worker_activity TO justobox_runtime;

INSERT INTO justobox.schema_version(version) VALUES(14) ON CONFLICT DO NOTHING;
