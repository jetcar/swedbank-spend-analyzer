"""Real scheduler processes and durable SQL claims; no app imports or clock mocks."""
import asyncio
from collections import Counter
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
import runpy
import subprocess
import tempfile
from threading import Event, Lock, Thread
from uuid import uuid4

import asyncpg
import httpx

from parity.fake_bank import FakeBank, booked_transfer
from parity.support import ParityCase, ROOT, free_port


class SchedulerBank:
    def __init__(self):
        # Reuse only the generated synthetic credential, not an application client.
        key_source = FakeBank('unused')
        self.key_path = key_source.key_path
        key_source.close()
        self.counts = Counter()
        self.failed = set()
        self.blocked = set()
        self.release = Event()
        self.lock = Lock()
        fixture = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                uid = self.path.split('/')[2]
                with fixture.lock:
                    fixture.counts[uid] += 1
                if uid in fixture.blocked:
                    # Longer than the test's bounded witness wait: the first worker
                    # cannot reach the witness and falsely prove the second ran.
                    fixture.release.wait(60)
                status = 502 if uid in fixture.failed else 200
                payload = {'error': 'synthetic bank failure'} if status == 502 else {
                    'transactions': [booked_transfer('scheduler-' + uid)]}
                if not self.headers.get('Authorization', '').startswith('Bearer '):
                    status, payload = 401, {'error': 'missing authentication'}
                body = json.dumps(payload).encode()
                self.send_response(status)
                self.send_header('Content-Type', 'application/json')
                self.send_header('Content-Length', str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_args):
                pass

        self.server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        self.thread = Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.url = f'http://127.0.0.1:{self.server.server_port}'

    def close(self):
        self.release.set()
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(5)


class SchedulerParityTest(ParityCase):
    async def asyncSetUp(self):
        # Scheduler discovery is database-wide, unlike owner-scoped HTTP tests.
        # Never let a full-suite run import tenants belonging to earlier cases.
        runner = runpy.run_path(str(ROOT / 'scripts/run-backend-parity.py'))
        self.database_url = await runner['provision'](os.environ['PARITY_DATABASE_URL'])
        await super().asyncSetUp()
        await self.stop_backend()
        self.bank = SchedulerBank()
        self.addAsyncCleanup(asyncio.to_thread, self.bank.close)
        self.uid = await self.db.fetchval('SELECT bank_account_id FROM accounts WHERE id=$1', self.account_id)
        self.environment.update({
            'ENABLE_BANKING_API_URL': self.bank.url,
            'ENABLE_BANKING_APP_ID': 'synthetic-parity-scheduler',
            'ENABLE_BANKING_PRIVATE_KEY_PATH': self.bank.key_path,
            'AUTO_SYNC_INTERVAL_SECONDS': '21600',
        })

    async def worker(self, *, owner=None, enabled=True):
        port = free_port()
        env = {**self.environment, 'AUTO_SYNC_ENABLED': '1' if enabled else '0',
               'BIND_ADDRESS': f'127.0.0.1:{port}', 'APP_PUBLIC_URL': f'http://127.0.0.1:{port}'}
        if owner:
            env.update(PASSI_LOCAL_OWNER_ID=owner, PASSI_LEGACY_OWNER_ID=owner)
        command = list(self.command)
        if os.environ['PARITY_BACKEND'] == 'python':
            command[-1] = str(port)
        log = tempfile.TemporaryFile(mode='w+b')
        self.addCleanup(log.close)
        process = subprocess.Popen(command, cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT)
        self.addAsyncCleanup(self.stop_worker, process)
        client = httpx.AsyncClient(base_url=f'http://127.0.0.1:{port}', timeout=10, trust_env=False)
        self.addAsyncCleanup(client.aclose)
        for _ in range(150):
            if process.poll() is not None:
                break
            try:
                if (await client.get('/health')).status_code == 200:
                    return process, client
            except httpx.TransportError:
                pass
            await asyncio.sleep(.1)
        log.seek(0)
        self.fail('Scheduler worker failed startup: ' + log.read().decode(errors='replace')[-4000:])

    async def stop_worker(self, process):
        if process.poll() is None:
            process.terminate()
            try:
                await asyncio.to_thread(process.wait, 10)
            except subprocess.TimeoutExpired:
                process.kill()
                await asyncio.to_thread(process.wait, 5)

    async def state(self, owner=None):
        return await self.db.fetchrow('SELECT * FROM control.bank_sync_states WHERE owner_id=$1', owner or self.owner)

    async def wait_state(self, owner=None, *, failed=False):
        for _ in range(200):
            row = await self.state(owner)
            if row and (row['last_error'] if failed else row['last_success_at']):
                return row
            await asyncio.sleep(.1)
        self.fail(f'Scheduler did not record {"failure" if failed else "success"} for synthetic owner')

    async def additional_owner(self):
        # Sorted after the primary tenant: its completion proves the scan passed it.
        other = 'zz-' + uuid4().hex + '@example.test'
        schema = 'tenant_' + sha256(other.encode()).hexdigest()[:24]
        seed, client = await self.worker(owner=other, enabled=False)
        self.assertEqual((await client.get('/api/accounts')).status_code, 200)
        await self.stop_worker(seed)
        uid = uuid4().hex
        session = await self.db.fetchval(f'INSERT INTO "{schema}".bank_sessions(owner_id,enable_session_id,bank_name,country,raw_data,created_at) VALUES($1,$2,\'Synthetic\',\'EE\',\'{{}}\',now()) RETURNING id', other, uuid4().hex)
        await self.db.execute(f'INSERT INTO "{schema}".accounts(session_id,bank_account_id,name,currency,balance_adjustment,monitored,raw_data) VALUES($1,$2,\'Synthetic\',\'EUR\',1000,true,\'{{}}\')', session, uid)
        return other, uid

    async def make_due(self, owner):
        await self.db.execute("UPDATE control.bank_sync_states SET last_attempt_at=now()-interval '7 hours',last_success_at=NULL WHERE owner_id=$1", owner)

    async def test_simultaneous_workers_serialize_on_locked_claim(self):
        await self.db.execute(
            'INSERT INTO control.bank_sync_states(owner_id) VALUES($1)', self.owner)
        barrier = await asyncpg.connect(self.database_url)
        self.addAsyncCleanup(barrier.close)
        transaction = barrier.transaction()
        await transaction.start()
        try:
            await barrier.fetchrow(
                'SELECT owner_id FROM control.bank_sync_states WHERE owner_id=$1 FOR UPDATE', self.owner)
            first, _ = await self.worker()
            second, _ = await self.worker()
            waiting = []
            for _ in range(200):
                # Both real server processes must reach the database claim before
                # release. A recently started or merely healthy server is insufficient.
                waiting = await self.db.fetch(
                    "SELECT pid FROM pg_stat_activity WHERE datname=current_database() "
                    "AND pid<>pg_backend_pid() AND wait_event_type='Lock' "
                    "AND query LIKE '%bank_sync_states%' AND state='active'")
                if len(waiting) >= 2:
                    break
                await asyncio.sleep(.1)
            self.assertEqual(len(waiting), 2, 'Both scheduler claims must wait on the SQL barrier')
            self.assertEqual(self.bank.counts[self.uid], 0)
        finally:
            await transaction.rollback()
        await self.wait_state()
        pids = [row['pid'] for row in waiting]
        for _ in range(200):
            active = await self.db.fetchval(
                "SELECT count(*) FROM pg_stat_activity WHERE pid=ANY($1::int[]) AND state='active'", pids)
            if active == 0:
                break
            await asyncio.sleep(.1)
        self.assertEqual(active, 0, 'Both claim statements must finish before counting calls')
        self.assertEqual(self.bank.counts[self.uid], 1)
        self.assertEqual(await self.db.fetchval(
            'SELECT count(*) FROM transactions WHERE account_id=$1', self.account_id), 1)
        await self.stop_worker(first)
        await self.stop_worker(second)

    async def test_competing_workers_claim_once_and_restart_obeys_durable_interval(self):
        witness, _ = await self.additional_owner()
        self.bank.blocked.add(self.uid)
        first, _ = await self.worker()
        for _ in range(100):
            if self.bank.counts[self.uid]:
                break
            await asyncio.sleep(.1)
        self.assertEqual(self.bank.counts[self.uid], 1)
        claimed = await self.state()
        self.assertIsNotNone(claimed['last_attempt_at'])
        second, _ = await self.worker()
        await self.wait_state(witness)
        self.assertEqual(self.bank.counts[self.uid], 1, 'Second process duplicated an in-flight claim')
        self.bank.release.set()
        saved = await self.wait_state()
        await self.stop_worker(first)
        await self.stop_worker(second)
        await self.make_due(witness)
        third, _ = await self.worker()
        await self.wait_state(witness)
        self.assertEqual(self.bank.counts[self.uid], 1)
        self.assertEqual(dict(await self.state()), dict(saved))
        await self.stop_worker(third)
        # Make only this synthetic tenant due without modifying the wall clock.
        await self.db.execute("UPDATE control.bank_sync_states SET last_attempt_at=now()-interval '7 hours' WHERE owner_id=$1", self.owner)
        fourth, _ = await self.worker()
        for _ in range(200):
            row = await self.state()
            if row['last_success_at'] > saved['last_success_at']:
                break
            await asyncio.sleep(.1)
        self.assertGreater(row['last_success_at'], saved['last_success_at'])
        self.assertEqual(self.bank.counts[self.uid], 2)
        self.assertEqual(await self.db.fetchval('SELECT count(*) FROM transactions WHERE account_id=$1', self.account_id), 1)
        await self.stop_worker(fourth)

    async def test_failed_owner_does_not_block_next_owner_and_retries_only_when_due(self):
        # Lexical order forces the failing tenant before the successful tenant.
        other, other_uid = await self.additional_owner()
        self.bank.failed.add(self.uid)
        first, _ = await self.worker()
        failure = await self.wait_state(failed=True)
        success = await self.wait_state(other)
        self.assertIsNone(failure['last_success_at'])
        self.assertIsNone(success['last_error'])
        self.assertEqual((self.bank.counts[self.uid], self.bank.counts[other_uid]), (1, 1))
        await self.stop_worker(first)
        self.bank.failed.clear()
        await self.make_due(other)
        second, _ = await self.worker()
        await self.wait_state(other)
        self.assertEqual(dict(await self.state()), dict(failure))
        self.assertEqual((self.bank.counts[self.uid], self.bank.counts[other_uid]), (1, 2))
        await self.stop_worker(second)
        await self.db.execute("UPDATE control.bank_sync_states SET last_attempt_at=now()-interval '7 hours' WHERE owner_id=$1", self.owner)
        third, _ = await self.worker()
        recovered = await self.wait_state()
        self.assertIsNone(recovered['last_error'])
        self.assertGreater(recovered['last_attempt_at'], failure['last_attempt_at'])
        self.assertEqual((self.bank.counts[self.uid], self.bank.counts[other_uid]), (2, 2))
        self.assertEqual(await self.db.fetchval('SELECT count(*) FROM transactions WHERE account_id=$1', self.account_id), 1)
        await self.stop_worker(third)
