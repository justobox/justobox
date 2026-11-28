\getenv migrator_password JULIM_MIGRATOR_PASSWORD
\getenv runtime_password JULIM_RUNTIME_PASSWORD
SET password_encryption = 'scram-sha-256';
SELECT format('CREATE ROLE julim_migrator LOGIN PASSWORD %L NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION', :'migrator_password')
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'julim_migrator') \gexec
SELECT format('CREATE ROLE julim_runtime LOGIN PASSWORD %L NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION', :'runtime_password')
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'julim_runtime') \gexec
SELECT 'CREATE DATABASE julim' WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = 'julim') \gexec
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname IN ('julim_migrator', 'julim_runtime')
               AND (rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls))
       OR EXISTS (SELECT FROM pg_auth_members m JOIN pg_roles r ON r.oid = m.member
                  WHERE r.rolname IN ('julim_migrator', 'julim_runtime'))
       OR EXISTS (SELECT FROM pg_database d JOIN pg_roles r ON r.oid = d.datdba
                  WHERE d.datname = 'julim' AND r.rolname IN ('julim_migrator', 'julim_runtime')) THEN
        RAISE EXCEPTION 'Julim database roles must be unprivileged and have no memberships';
    END IF;
END $$;
\connect julim
REVOKE ALL ON DATABASE julim FROM PUBLIC;
REVOKE ALL ON DATABASE julim FROM julim_runtime, julim_migrator;
GRANT CONNECT ON DATABASE julim TO julim_migrator, julim_runtime;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
SELECT 'CREATE SCHEMA julim AUTHORIZATION julim_migrator'
WHERE NOT EXISTS (SELECT FROM pg_namespace WHERE nspname = 'julim') \gexec
DO $$ BEGIN
    IF NOT EXISTS (SELECT FROM pg_namespace n JOIN pg_roles r ON r.oid = n.nspowner
                   WHERE n.nspname = 'julim' AND r.rolname = 'julim_migrator') THEN
        RAISE EXCEPTION 'Unexpected Julim schema owner';
    END IF;
END $$;
REVOKE ALL ON SCHEMA julim FROM PUBLIC, julim_runtime;
GRANT USAGE ON SCHEMA julim TO julim_runtime;
