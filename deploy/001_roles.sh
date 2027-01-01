#!/usr/bin/env bash
set -euo pipefail
export JUSTOBOX_MIGRATOR_PASSWORD="$(cat /run/secrets/migrator)"
export JUSTOBOX_RUNTIME_PASSWORD="$(cat /run/secrets/runtime)"
psql --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" --set ON_ERROR_STOP=1 <<'SQL'
\getenv migrator_password JUSTOBOX_MIGRATOR_PASSWORD
\getenv runtime_password JUSTOBOX_RUNTIME_PASSWORD
CREATE ROLE justobox_migrator LOGIN PASSWORD :'migrator_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE justobox_runtime LOGIN PASSWORD :'runtime_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE justobox_outbound_worker NOLOGIN;
REVOKE ALL ON DATABASE justobox FROM PUBLIC;
GRANT CONNECT ON DATABASE justobox TO justobox_migrator, justobox_runtime;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
CREATE SCHEMA justobox AUTHORIZATION justobox_migrator;
GRANT USAGE ON SCHEMA justobox TO justobox_runtime;
SQL
unset JUSTOBOX_MIGRATOR_PASSWORD JUSTOBOX_RUNTIME_PASSWORD
