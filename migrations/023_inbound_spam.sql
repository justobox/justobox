CREATE TABLE IF NOT EXISTS justobox.inbound_spam_results (
    -- The scan result has no independent lifecycle after its message is purged.
    message_id bigint PRIMARY KEY REFERENCES justobox.messages (id) ON DELETE CASCADE,
    result jsonb NOT NULL
);
ALTER TABLE justobox.inbound_spam_results ENABLE ROW LEVEL SECURITY;
ALTER TABLE justobox.inbound_spam_results FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS inbound_spam_result_insert ON justobox.inbound_spam_results;
CREATE POLICY inbound_spam_result_insert ON justobox.inbound_spam_results FOR INSERT TO justobox_runtime
    WITH CHECK (EXISTS (SELECT 1 FROM justobox.messages WHERE id = message_id));
GRANT INSERT ON justobox.inbound_spam_results TO justobox_runtime;

INSERT INTO justobox.schema_version(version) VALUES(23) ON CONFLICT DO NOTHING;
