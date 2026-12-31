\getenv migrator_password JUSTOBOX_MIGRATOR_PASSWORD
\getenv runtime_password JUSTOBOX_RUNTIME_PASSWORD
SET password_encryption = 'scram-sha-256';
SELECT format('CREATE ROLE justobox_migrator LOGIN PASSWORD %L NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION', :'migrator_password')
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'justobox_migrator') \gexec
SELECT format('CREATE ROLE justobox_runtime LOGIN PASSWORD %L NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION', :'runtime_password')
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'justobox_runtime') \gexec
-- Reserve an isolated role for the shared worker before granting queue access.
SELECT 'CREATE ROLE justobox_outbound_worker NOLOGIN'
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'justobox_outbound_worker') \gexec
SELECT 'CREATE DATABASE justobox' WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = 'justobox') \gexec
DO $$ BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'justobox_outbound_worker' AND rolcanlogin)
       OR EXISTS (SELECT FROM pg_roles WHERE rolname IN ('justobox_migrator', 'justobox_runtime', 'justobox_outbound_worker')
               AND (rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls))
       OR EXISTS (SELECT FROM pg_auth_members m JOIN pg_roles r ON r.oid = m.member
                  WHERE r.rolname IN ('justobox_migrator', 'justobox_runtime', 'justobox_outbound_worker')
                     OR m.roleid = 'justobox_outbound_worker'::regrole)
       OR EXISTS (SELECT FROM pg_database d JOIN pg_roles r ON r.oid = d.datdba
                  WHERE d.datname = 'justobox' AND r.rolname IN ('justobox_migrator', 'justobox_runtime', 'justobox_outbound_worker')) THEN
        RAISE EXCEPTION 'Justobox database roles must be unprivileged and have no memberships';
    END IF;
END $$;
\connect justobox
REVOKE ALL ON DATABASE justobox FROM PUBLIC;
REVOKE ALL ON DATABASE justobox FROM justobox_runtime, justobox_migrator, justobox_outbound_worker;
GRANT CONNECT ON DATABASE justobox TO justobox_migrator, justobox_runtime;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
SELECT 'CREATE SCHEMA justobox AUTHORIZATION justobox_migrator'
WHERE NOT EXISTS (SELECT FROM pg_namespace WHERE nspname = 'justobox') \gexec
DO $$ BEGIN
    IF NOT EXISTS (SELECT FROM pg_namespace n JOIN pg_roles r ON r.oid = n.nspowner
                   WHERE n.nspname = 'justobox' AND r.rolname = 'justobox_migrator') THEN
        RAISE EXCEPTION 'Unexpected Justobox schema owner';
    END IF;
END $$;
REVOKE ALL ON SCHEMA justobox FROM PUBLIC, justobox_runtime, justobox_outbound_worker;
GRANT USAGE ON SCHEMA justobox TO justobox_runtime;
