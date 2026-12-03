#!/bin/bash
# Root-owned recovery of the installed release only; never fetch or restore data.
set -euo pipefail
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
[[ $EUID == 0 ]] || { echo 'Root is required' >&2; exit 2; }
cd /opt/finance
exec 9>/var/lock/finance-deploy.lock
flock -w 600 9

# Validate installed/staged configuration and the independently managed database.
# Never start, recreate or initialize the shared PostgreSQL container.
validate_database() {
    python3 - "$1" "$2" <<'DB_CHECK'
import json
import subprocess
import sys
from urllib.parse import urlsplit

def docker(*args):
    return subprocess.check_output(['docker', *args], text=True, stderr=subprocess.DEVNULL)

try:
    config = json.loads(docker('compose', '--project-directory', '/opt/finance',
                              '--env-file', sys.argv[1], '-f', sys.argv[2], 'config', '--format', 'json'))
    services = config['services']
    assert set(services) == {'app', 'mcp', 'gateway', 'bank-egress'}
    assert not config.get('volumes')
    assert config['networks']['private']['external'] is True
    assert config['networks']['private']['name'] == 'finance_private'
    for name in ('app', 'mcp'):
        service = services[name]
        assert set(service['networks']) == {'private'}
        target = urlsplit(service['environment']['DATABASE_URL'])
        assert target.scheme in ('postgresql', 'postgresql+asyncpg')
        assert target.hostname == 'finance-db' and target.port == 5432
        assert target.username == 'finance' and target.path == '/finance'
        assert not target.query and not target.fragment
    container = json.loads(docker('inspect', 'postgres'))[0]
    assert container['State']['Running'] is True
    assert 'finance-db' in container['NetworkSettings']['Networks']['finance_private']['Aliases']
    assert json.loads(docker('network', 'inspect', 'finance_private'))[0]['Internal'] is True
    role = docker('exec', 'postgres', 'psql', '-X', '-U', 'postgres', '-d', 'finance',
                  '-At', '-v', 'ON_ERROR_STOP=1', '-c',
                  "SELECT NOT rolsuper AND NOT rolcreatedb AND NOT rolcreaterole AND NOT rolreplication AND NOT rolbypassrls AND rolcanlogin FROM pg_roles WHERE rolname = 'finance'")
    assert role.strip() == 't'
    database = docker('exec', 'postgres', 'psql', '-X', '-U', 'postgres', '-d', 'finance',
                      '-At', '-v', 'ON_ERROR_STOP=1', '-c',
                      "SELECT pg_get_userbyid(datdba) = 'finance' AND to_regclass('control.auth_sessions') IS NOT NULL AND to_regclass('control.bank_sync_states') IS NOT NULL AND to_regclass('control.pending_bank_authorizations') IS NOT NULL FROM pg_database WHERE datname = 'finance'")
    assert database.strip() == 't'
except Exception:
    sys.exit('Shared finance database or deployment configuration is invalid; refusing operation.')
DB_CHECK
}

validate_database .env.server docker-compose.server.yml
docker compose --project-name finance --env-file .env.server -f docker-compose.server.yml \
    up -d --no-build --pull never --no-recreate --wait --wait-timeout 120
