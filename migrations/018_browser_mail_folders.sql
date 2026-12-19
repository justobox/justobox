ALTER TABLE justobox.messages ADD COLUMN IF NOT EXISTS archived boolean NOT NULL DEFAULT false;
ALTER TABLE justobox.sent_messages ADD COLUMN IF NOT EXISTS archived boolean NOT NULL DEFAULT false;

CREATE INDEX IF NOT EXISTS messages_archive
    ON justobox.messages (tenant_id, account_id, received_at DESC, id DESC) WHERE archived;
CREATE INDEX IF NOT EXISTS sent_messages_archive
    ON justobox.sent_messages (tenant_id, account_id, created_at DESC, id DESC) WHERE archived;

GRANT UPDATE (archived) ON justobox.messages, justobox.sent_messages TO justobox_runtime;

INSERT INTO justobox.schema_version(version) VALUES(18) ON CONFLICT DO NOTHING;
