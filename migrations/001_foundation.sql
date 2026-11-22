SELECT pg_advisory_xact_lock(742019001);
CREATE TABLE IF NOT EXISTS julim.schema_version (
    version integer PRIMARY KEY CHECK (version = 1)
);
INSERT INTO julim.schema_version (version) VALUES (1) ON CONFLICT DO NOTHING;
GRANT SELECT ON julim.schema_version TO julim_runtime;
