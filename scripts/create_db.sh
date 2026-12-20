#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "Usage: $0 <db_name>" >&2
    echo "Creates a local test Postgres database, user, and password all named <db_name>." >&2
}

if [[ "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
    usage
    exit 0
fi

if [[ $# -ne 1 ]]; then
    usage
    exit 1
fi

DB_NAME="$1"

if [[ ! "$DB_NAME" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
    echo "Invalid db name: $DB_NAME" >&2
    echo "Use letters, numbers, and underscores only; first character must be a letter or underscore." >&2
    exit 1
fi

DB_USER="$DB_NAME"
DB_PASSWORD="$DB_NAME"

echo "Creating PostgreSQL test database '$DB_NAME' with user/password '$DB_USER'..."

sudo -u postgres psql -v ON_ERROR_STOP=1 -d postgres \
    -v db_name="$DB_NAME" \
    -v db_user="$DB_USER" \
    -v db_password="$DB_PASSWORD" <<'SQL'
SELECT format('CREATE USER %I CREATEDB', :'db_user')
WHERE NOT EXISTS (
    SELECT 1 FROM pg_catalog.pg_roles WHERE rolname = :'db_user'
)\gexec

ALTER USER :"db_user" WITH ENCRYPTED PASSWORD :'db_password' CREATEDB;

SELECT format('CREATE DATABASE %I OWNER %I', :'db_name', :'db_user')
WHERE NOT EXISTS (
    SELECT 1 FROM pg_database WHERE datname = :'db_name'
)\gexec

ALTER DATABASE :"db_name" OWNER TO :"db_user";
GRANT ALL PRIVILEGES ON DATABASE :"db_name" TO :"db_user";
SQL

sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" \
    -v db_user="$DB_USER" <<'SQL'
GRANT ALL ON SCHEMA public TO :"db_user";
GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO :"db_user";
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO :"db_user";
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT ALL ON TABLES TO :"db_user";
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT ALL ON SEQUENCES TO :"db_user";
SQL

echo "Ready."
echo "DATABASE_URL=postgres://$DB_USER:$DB_PASSWORD@localhost/$DB_NAME"
