SELECT pg_advisory_xact_lock(742019001);
CREATE TABLE IF NOT EXISTS justobox.schema_version (
    version integer PRIMARY KEY CHECK (version = 1)
);
INSERT INTO justobox.schema_version (version) VALUES (1) ON CONFLICT DO NOTHING;
GRANT SELECT ON justobox.schema_version TO justobox_runtime;
