"""Isolated fixture support. No imports from either application implementation."""
import asyncio
from datetime import datetime
from decimal import Decimal
from hashlib import sha256
import ipaddress
import os
import re
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import unittest
from uuid import uuid4

import asyncpg
import httpx


ROOT = Path(__file__).resolve().parents[2]


def free_port():
    with socket.socket() as listener:
        listener.bind(('127.0.0.1', 0))
        return listener.getsockname()[1]


@unittest.skipUnless(os.environ.get('PARITY_BACKEND'), 'Use scripts/run-backend-parity.py for isolated HTTP tests')
class ParityCase(unittest.IsolatedAsyncioTestCase):
    month = '2098-06'

    async def asyncSetUp(self):
        self.owner = f'parity-{uuid4().hex}@example.test'
        self.schema = 'tenant_' + sha256(self.owner.encode()).hexdigest()[:24]
        # A global scheduler discovers every tenant; its fixture may provision a
        # separate database. Both paths pass the same safety validation below.
        self.database_url = getattr(self, 'database_url', os.environ['PARITY_DATABASE_URL'])
        # The runner creates this database; refuse to use ordinary app databases.
        from urllib.parse import urlsplit
        target = urlsplit(self.database_url)
        try:
            local = ipaddress.ip_address(target.hostname or '').is_loopback
        except ValueError:
            local = target.hostname in {'localhost', 'host.docker.internal'}
        if (not local or target.scheme != 'postgresql' or target.query or target.fragment
                or not re.fullmatch('/bank_parity_[0-9a-f]{32}', target.path)):
            raise RuntimeError('A dedicated bank_parity_ database is required')
        self.port = free_port()
        self.base_url = f'http://127.0.0.1:{self.port}'
        self.log = tempfile.TemporaryFile(mode='w+b')
        self.addCleanup(self.log.close)
        self.environment = {
            **{key: value for key, value in os.environ.items()
               if key.lower() not in {'http_proxy', 'https_proxy', 'all_proxy', 'no_proxy'}},
            'NO_PROXY': '*',
            'no_proxy': '*',
            'DATABASE_URL': self.database_url,
            'PASSI_AUTH_ENABLED': '0',
            'PASSI_LOCAL_OWNER_ID': self.owner,
            'PASSI_LEGACY_OWNER_ID': self.owner,
            'AUTO_SYNC_ENABLED': '0',
            'APP_PUBLIC_URL': self.base_url,
            'BIND_ADDRESS': f'127.0.0.1:{self.port}',
            'FRONTEND_DIR': str(ROOT / 'frontend-dist'),
            'PASSI_SESSION_SECRET': 'synthetic-parity-secret-not-a-real-credential',
            # Never inherit real bank/OIDC endpoints from a developer's environment.
            'ENABLE_BANKING_API_URL': 'http://127.0.0.1:9',
            'PASSI_ISSUER': 'http://127.0.0.1:9',
            'PASSI_TOKEN_ENDPOINT': 'http://127.0.0.1:9/token',
            'PASSI_JWKS_ENDPOINT': 'http://127.0.0.1:9/jwks',
            'PASSI_EGRESS_BASE_URL': '',
        }
        if os.environ['PARITY_BACKEND'] == 'python':
            self.environment['DATABASE_URL'] = self.database_url.replace('postgresql://', 'postgresql+asyncpg://')
            self.command = [sys.executable, '-m', 'uvicorn', 'app.main:app', '--host', '127.0.0.1', '--port', str(self.port)]
        else:
            self.command = [os.environ['PARITY_RUST_BINARY']]
        self.client = httpx.AsyncClient(base_url=self.base_url, timeout=15, trust_env=False)
        self.addAsyncCleanup(self.client.aclose)
        await self.start_backend()
        await self.request('GET', '/api/accounts')
        self.db = await asyncpg.connect(self.database_url)
        self.addAsyncCleanup(self.db.close)
        await self.db.execute('SELECT set_config(\'search_path\',$1,false)', f'"{self.schema}",pg_catalog')
        self.account_id = await self.account()

    async def start_backend(self):
        self.process = subprocess.Popen(self.command, cwd=ROOT, env=self.environment,
                                        stdout=self.log, stderr=subprocess.STDOUT)
        self.addAsyncCleanup(self.stop_backend)
        for _ in range(150):
            if self.process.poll() is not None:
                break
            try:
                response = await self.client.get('/health')
                if response.status_code == 200:
                    return
            except httpx.TransportError:
                pass
            await asyncio.sleep(.1)
        self.log.seek(0)
        raise AssertionError('Backend did not start:\n' + self.log.read().decode(errors='replace')[-6000:])

    async def stop_backend(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                await asyncio.to_thread(self.process.wait, 10)
            except subprocess.TimeoutExpired:
                self.process.kill()
                await asyncio.to_thread(self.process.wait, 5)

    async def request(self, method, path, body=None, status=200):
        response = await self.client.request(method, path, json=body)
        self.assertEqual(response.status_code, status, f'{method} {path}: {response.text}')
        if response.content:
            self.assertIn('application/json', response.headers.get('content-type', ''),
                          f'{method} {path}: expected JSON, got {response.text}')
        return response.json() if response.content else None

    async def account(self, currency='EUR', balance='1000', monitored=True):
        session = await self.db.fetchval(
            "INSERT INTO bank_sessions(owner_id,enable_session_id,bank_name,country,raw_data,created_at) "
            "VALUES($1,$2,'Parity bank','EE','{}',now()) RETURNING id", self.owner, uuid4().hex)
        return await self.db.fetchval(
            "INSERT INTO accounts(session_id,bank_account_id,name,currency,balance_adjustment,monitored,raw_data) "
            "VALUES($1,$2,'Synthetic account',$3,$4,$5,'{}') RETURNING id",
            session, uuid4().hex, currency, Decimal(balance), monitored)

    async def transaction(self, amount='30', category_id=None, *, account=None, currency='EUR',
                          direction='DBIT', month=None, excluded=False, value_only=False):
        date = datetime.fromisoformat((month or self.month) + '-05T00:00:00+00:00')
        return await self.db.fetchval(
            "INSERT INTO transactions(account_id,external_id,booking_date,value_date,amount,currency,direction,"
            "category_id,excluded_from_statistics,description,raw_data) "
            "VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,'Synthetic payment','{}') RETURNING id",
            account or self.account_id, uuid4().hex, None if value_only else date, date,
            Decimal(amount), currency, direction, category_id, excluded)

    async def category(self, name='Food', budget='100', **settings):
        row = await self.request('POST', '/api/categories', {'name': name, 'month': self.month, 'budget': budget})
        if settings:
            await self.request('PATCH', f'/api/categories/{row["id"]}', settings)
        return row['id']

    async def item(self, name='Repair', amount='50', direction='DBIT', **settings):
        return await self.request('POST', '/api/plan/items', {
            'name': name, 'amount': amount, 'direction': direction,
            'currency': 'EUR', 'month': self.month, **settings})

    async def plan(self, month=None):
        return await self.request('GET', f'/api/plan?month={month or self.month}&language=en')
