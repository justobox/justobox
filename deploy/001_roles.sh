#!/usr/bin/env bash
set -euo pipefail
export JULIM_MIGRATOR_PASSWORD="$(cat /run/secrets/migrator)"
export JULIM_RUNTIME_PASSWORD="$(cat /run/secrets/runtime)"
psql --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" --set ON_ERROR_STOP=1 <<'SQL'
\getenv migrator_password JULIM_MIGRATOR_PASSWORD
\getenv runtime_password JULIM_RUNTIME_PASSWORD
CREATE ROLE julim_migrator LOGIN PASSWORD :'migrator_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE julim_runtime LOGIN PASSWORD :'runtime_password' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
REVOKE ALL ON DATABASE julim FROM PUBLIC;
GRANT CONNECT ON DATABASE julim TO julim_migrator, julim_runtime;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
CREATE SCHEMA julim AUTHORIZATION julim_migrator;
GRANT USAGE ON SCHEMA julim TO julim_runtime;
SQL
unset JULIM_MIGRATOR_PASSWORD JULIM_RUNTIME_PASSWORD
