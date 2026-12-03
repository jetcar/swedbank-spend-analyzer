"""Exercise deployment guards without accessing the host Docker daemon."""
import copy
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]


class DatabaseGuardTests(unittest.TestCase):
    script_name = 'finance-start.sh'
    def setUp(self):
        self.config = {
            'services': {name: {'networks': {'private': {}}, 'environment': {
                'DATABASE_URL': 'postgresql://finance:secret@finance-db:5432/finance'
            }} for name in ('app', 'mcp', 'gateway', 'bank-egress')},
            'networks': {'private': {'external': True, 'name': 'finance_private'}},
        }
        self.container = [{'State': {'Running': True}, 'NetworkSettings': {'Networks': {
            'finance_private': {'Aliases': ['finance-db']}
        }}}]
        self.network = [{'Internal': True}]
        self.role = 't\n'
        self.database = 't\n'

    def check_guard(self):
        def docker(args, **kwargs):
            if args[1] == 'compose':
                return json.dumps(self.config)
            if args[1] == 'inspect':
                return json.dumps(self.container)
            if args[1] == 'network':
                return json.dumps(self.network)
            self.assertEqual(args[1:9], ['exec', 'postgres', 'psql', '-X', '-U', 'postgres', '-d', 'finance'])
            return self.database if 'pg_database' in args[-1] else self.role
        script = (ROOT / 'deploy' / self.script_name).read_text()
        payload = script.split("<<'DB_CHECK'\n", 1)[1].split('\nDB_CHECK', 1)[0]
        with patch.object(sys, 'argv', ['guard', 'env', 'compose']), patch('subprocess.check_output', side_effect=docker):
            exec(compile(payload, self.script_name, 'exec'), {})

    def test_existing_shared_database_is_accepted(self):
        self.check_guard()

    def test_local_database_service_or_volume_is_rejected(self):
        for item in ('service', 'volume'):
            original = copy.deepcopy(self.config)
            if item == 'service':
                self.config['services']['postgres'] = {}
            else:
                self.config['volumes'] = {'postgres_data': {}}
            with self.assertRaises(SystemExit):
                self.check_guard()
            self.config = original

    def test_wrong_database_targets_do_not_expose_credentials(self):
        for url in ('postgresql://finance:secret@postgres:5432/finance',
                    'postgresql://postgres:secret@finance-db:5432/finance',
                    'postgresql://finance:secret@finance-db:5432/passi',
                    'postgresql://finance:secret@finance-db:5432/finance?host=other',
                    'postgresql://finance:secret@finance-db:wrong/finance'):
            self.config['services']['app']['environment']['DATABASE_URL'] = url
            with self.assertRaises(SystemExit) as error:
                self.check_guard()
            self.assertNotIn('secret', str(error.exception))

    def test_stopped_database_is_rejected(self):
        self.container[0]['State']['Running'] = False
        with self.assertRaises(SystemExit):
            self.check_guard()

    def test_missing_alias_is_rejected(self):
        self.container[0]['NetworkSettings']['Networks']['finance_private']['Aliases'] = []
        with self.assertRaises(SystemExit):
            self.check_guard()

    def test_noninternal_network_is_rejected(self):
        self.network[0]['Internal'] = False
        with self.assertRaises(SystemExit):
            self.check_guard()

    def test_privileged_or_missing_role_is_rejected(self):
        for result in ('f\n', ''):
            self.role = result
            with self.assertRaises(SystemExit):
                self.check_guard()

    def test_empty_database_or_wrong_owner_is_rejected(self):
        for result in ('f\n', ''):
            self.database = result
            with self.assertRaises(SystemExit):
                self.check_guard()

    def test_database_errors_fail_closed(self):
        with patch('subprocess.check_output', side_effect=subprocess.CalledProcessError(1, 'docker')):
            script = (ROOT / 'deploy' / self.script_name).read_text()
            payload = script.split("<<'DB_CHECK'\n", 1)[1].split('\nDB_CHECK', 1)[0]
            with patch.object(sys, 'argv', ['guard', 'env', 'compose']), self.assertRaises(SystemExit):
                exec(compile(payload, 'guard', 'exec'), {})

    def test_deploy_guards_both_releases_before_backup(self):
        script = (ROOT / 'deploy/finance-deploy.sh').read_text()
        for guard in ('validate_database .env.server docker-compose.server.yml',
                      'validate_database "$stage/.env.server" "$stage/docker-compose.server.yml"'):
            self.assertLess(script.index(guard), script.index('pg_dump'))
        self.assertIn('docker exec postgres pg_dump -U postgres -d finance -Fc', script)
        self.assertNotIn('up -d --no-build --pull never --no-recreate --wait --wait-timeout 120 postgres', script)



class DeployDatabaseGuardTests(DatabaseGuardTests):
    script_name = 'finance-deploy.sh'


@unittest.skipUnless(os.name == 'posix', 'Linux recovery script')
class RecoveryTests(unittest.TestCase):
    def run_recovery(self, guard_ok=True, lock_ok=True):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            log = root / 'calls'
            commands = {
                'docker': f'echo "$*" >> "{log}"',
                'flock': f'exit {0 if lock_ok else 1}',
                'python3': f'cat >/dev/null; echo guard >> "{log}"; exit {0 if guard_ok else 1}',
            }
            for name, body in commands.items():
                command = root / name
                command.write_text('#!/bin/bash\n' + body + '\n')
                command.chmod(0o755)
            script = (ROOT / 'deploy/finance-start.sh').read_text()
            script = script.replace('export PATH=/usr/sbin:/usr/bin:/sbin:/bin', f'export PATH={root}:/usr/bin:/bin')
            script = script.replace('[[ $EUID == 0 ]]', '[[ 1 == 1 ]]')
            script = script.replace('cd /opt/finance', f'cd "{root}"')
            script = script.replace('/var/lock/finance-deploy.lock', str(root / 'lock'))
            result = subprocess.run(['bash', '-c', script], capture_output=True, text=True)
            return result.returncode, log.read_text() if log.exists() else ''

    def test_existing_database_starts_only_installed_containers(self):
        code, calls = self.run_recovery()
        self.assertEqual(code, 0)
        self.assertTrue(calls.startswith('guard\n'))
        self.assertIn('--no-build --pull never --no-recreate --wait', calls)
        self.assertIn('--project-name finance', calls)

    def test_guard_failure_prevents_start(self):
        code, calls = self.run_recovery(guard_ok=False)
        self.assertNotEqual(code, 0)
        self.assertEqual(calls, 'guard\n')

    def test_busy_deployment_lock_prevents_docker_access(self):
        code, calls = self.run_recovery(lock_ok=False)
        self.assertNotEqual(code, 0)
        self.assertEqual(calls, '')

if __name__ == '__main__':
    unittest.main()
