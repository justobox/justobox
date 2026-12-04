ALTER TABLE justobox.sent_recipients
    ADD COLUMN IF NOT EXISTS role text NOT NULL DEFAULT 'to'
    CHECK (role IN ('to', 'cc', 'bcc'));

INSERT INTO justobox.schema_version (version) VALUES (17) ON CONFLICT DO NOTHING;
