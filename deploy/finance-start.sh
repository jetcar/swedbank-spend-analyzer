#!/bin/bash
# Root-owned recovery of the installed release only; never fetch or restore data.
set -euo pipefail
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
[[ $EUID == 0 ]] || { echo 'Root is required' >&2; exit 2; }
cd /opt/finance
exec 9>/var/lock/finance-deploy.lock
flock -w 600 9

# Refuse to silently initialize a fresh database if its volume is missing.
data_dir=$(docker volume inspect finance_postgres_data --format '{{.Mountpoint}}')
[[ -s "$data_dir/PG_VERSION" ]] || { echo 'Existing finance database is missing; refusing startup.' >&2; exit 1; }
docker compose --project-name finance --env-file .env.server -f docker-compose.server.yml \
    up -d --no-build --pull never --no-recreate --wait --wait-timeout 120
