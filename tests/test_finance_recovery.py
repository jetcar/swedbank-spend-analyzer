"""Exercise the recovery shell with fake Docker, never the host daemon."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


@unittest.skipUnless(os.name == "posix", "Linux recovery script")
class RecoveryTests(unittest.TestCase):
    def run_recovery(self, volume=True, initialized=True, lock_ok=True):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            data = root / "data"
            data.mkdir()
            if initialized:
                (data / "PG_VERSION").write_text("17\n")
            log = root / "calls"
            docker = root / "docker"
            docker.write_text(
                '#!/bin/bash\n'
                f'echo "$*" >> "{log}"\n'
                'if [[ $1 == volume ]]; then\n'
                + (f'echo "{data}"\n' if volume else 'exit 1\n')
                + 'fi\n'
            )
            docker.chmod(0o755)
            flock = root / "flock"
            flock.write_text(f'#!/bin/bash\nexit {0 if lock_ok else 1}\n')
            flock.chmod(0o755)
            script = (ROOT / "deploy/finance-start.sh").read_text()
            script = script.replace('export PATH=/usr/sbin:/usr/bin:/sbin:/bin', f'export PATH={root}:/usr/bin:/bin')
            script = script.replace('[[ $EUID == 0 ]]', '[[ 1 == 1 ]]')
            script = script.replace('cd /opt/finance', f'cd "{root}"')
            script = script.replace('/var/lock/finance-deploy.lock', str(root / 'lock'))
            result = subprocess.run(['bash', '-c', script], capture_output=True, text=True)
            return result.returncode, log.read_text() if log.exists() else ''

    def test_existing_database_starts_only_installed_containers(self):
        code, calls = self.run_recovery()
        self.assertEqual(code, 0)
        self.assertIn('--no-build --pull never --no-recreate --wait', calls)
        self.assertIn('--project-name finance', calls)

    def test_missing_volume_refuses_start(self):
        code, calls = self.run_recovery(volume=False)
        self.assertNotEqual(code, 0)
        self.assertNotIn('compose', calls)

    def test_empty_volume_refuses_start(self):
        code, calls = self.run_recovery(initialized=False)
        self.assertNotEqual(code, 0)
        self.assertNotIn('compose', calls)

    def test_busy_deployment_lock_prevents_docker_access(self):
        code, calls = self.run_recovery(lock_ok=False)
        self.assertNotEqual(code, 0)
        self.assertEqual(calls, '')

    def test_deploy_guards_database_before_backup(self):
        script = (ROOT / 'deploy/finance-deploy.sh').read_text()
        self.assertLess(script.index('PG_VERSION'), script.index('pg_dump'))
        self.assertIn('--no-build --pull never --no-recreate', script)


if __name__ == '__main__':
    unittest.main()
