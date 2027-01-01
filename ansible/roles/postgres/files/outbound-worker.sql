\getenv worker_password JUSTOBOX_WORKER_PASSWORD
BEGIN;
DO $$ BEGIN
    IF to_regrole('justobox_outbound_worker') IS NULL THEN
        CREATE ROLE justobox_outbound_worker NOLOGIN;
    END IF;
    IF EXISTS (
        SELECT FROM pg_roles
        WHERE rolname = 'justobox_outbound_worker'
          AND (rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls)
    ) OR EXISTS (
        SELECT FROM pg_auth_members
        WHERE member = 'justobox_outbound_worker'::regrole OR roleid = 'justobox_outbound_worker'::regrole
    ) OR EXISTS (
        SELECT FROM pg_database
        WHERE datname = current_database() AND datdba = 'justobox_outbound_worker'::regrole
    ) THEN
        RAISE EXCEPTION 'Outbound worker must be unprivileged and have no memberships';
    END IF;
END $$;
SET LOCAL password_encryption = 'scram-sha-256';
ALTER ROLE justobox_outbound_worker LOGIN PASSWORD :'worker_password';
GRANT CONNECT ON DATABASE justobox TO justobox_outbound_worker;
COMMIT;
