"""Same signed-token and MCP wire-protocol contracts through real nginx."""
import asyncio
import json
import os
import subprocess
import sys
import time
from uuid import uuid4

import httpx
import jwt
from cryptography.hazmat.primitives.asymmetric import rsa

from .fake_identity import FakeIdentity
from .mcp_gateway import NginxGateway
from .support import ParityCase, ROOT, free_port


class McpNetworkParity(ParityCase):
    async def asyncSetUp(self):
        await super().asyncSetUp()
        self.other_owner = f'parity-{uuid4().hex}@example.test'
        self.issuer = FakeIdentity(self.owner)
        self.addCleanup(self.issuer.close)
        mcp_port = free_port()
        self.gateway = NginxGateway(self.port, mcp_port)
        self.addAsyncCleanup(self.gateway.close)
        self.resource = self.gateway.mcp_url + '/mcp'
        self.environment.update({
            'PASSI_AUTH_ENABLED': '1', 'MCP_OAUTH_ENABLED': '1',
            'PASSI_ALLOWED_EMAILS': f'{self.owner},{self.other_owner}',
            'PASSI_CLIENT_ID': 'synthetic-client',
            'PASSI_CLIENT_SECRET': 'synthetic-secret',
            'PASSI_ISSUER': self.issuer.url,
            'PASSI_JWKS_ENDPOINT': self.issuer.url + '/jwks',
            'PASSI_TOKEN_ENDPOINT': self.issuer.url + '/token',
            'PASSI_AUTHORIZATION_ENDPOINT': self.issuer.url + '/authorize',
            'PASSI_RESOURCE': self.resource,
            'APP_PUBLIC_URL': self.gateway.mcp_url,
            'APP_BASE_URL': self.base_url,
            'MCP_HOST': '127.0.0.1', 'MCP_PORT': str(mcp_port),
            'MCP_ALLOWED_HOSTS': f'127.0.0.1:{self.gateway.mcp_port}',
            'MCP_ALLOWED_ORIGINS': self.gateway.mcp_url,
        })
        await self.stop_backend()
        await self.start_backend()
        mcp_environment = {**self.environment, 'BIND_ADDRESS': f'127.0.0.1:{mcp_port}'}
        command = ([sys.executable, '-m', 'app.mcp_server'] if os.environ['PARITY_BACKEND'] == 'python'
                   else [os.environ['PARITY_RUST_BINARY'], '--mcp-only'])
        self.mcp_process = subprocess.Popen(command, cwd=ROOT, env=mcp_environment,
                                            stdout=self.log, stderr=subprocess.STDOUT)
        self.addAsyncCleanup(self.stop_mcp)
        await self.gateway.start()
        self.wire = httpx.AsyncClient(timeout=15, trust_env=False)
        self.addAsyncCleanup(self.wire.aclose)
        for _ in range(100):
            response = await self.wire.get(self.gateway.mcp_url + '/.well-known/oauth-protected-resource/mcp')
            if response.status_code == 200:
                break
            if self.mcp_process.poll() is not None:
                self.log.seek(0)
                self.fail('MCP exited: ' + self.log.read().decode(errors='replace')[-6000:])
            await asyncio.sleep(.1)
        self.assertEqual(response.status_code, 200, response.text)
        self.token = self.signed_token(self.owner)

    async def stop_mcp(self):
        if self.mcp_process.poll() is None:
            self.mcp_process.terminate()
            try:
                await asyncio.to_thread(self.mcp_process.wait, 10)
            except subprocess.TimeoutExpired:
                self.mcp_process.kill()
                await asyncio.to_thread(self.mcp_process.wait, 5)

    def signed_token(self, owner, **overrides):
        now = int(time.time())
        claims = {'iss': self.issuer.url, 'aud': self.resource, 'sub': owner,
                  'email': owner, 'scope': 'email', 'client_id': 'synthetic-client',
                  'jti': uuid4().hex, 'iat': now, 'exp': now + 300, **overrides}
        return jwt.encode(claims, self.issuer.key, algorithm='RS256', headers={'kid': 'synthetic-key'})

    async def rpc(self, method, params, *, token=None, session=None, notification=False):
        headers = {'Authorization': f'Bearer {token or self.token}',
                   'Accept': 'application/json, text/event-stream',
                   'MCP-Protocol-Version': '2025-03-26'}
        if session:
            headers['Mcp-Session-Id'] = session
        body = {'jsonrpc': '2.0', 'method': method, 'params': params}
        if not notification:
            body['id'] = uuid4().hex
        response = await self.wire.post(self.resource, headers=headers, json=body)
        self.assertEqual(response.status_code, 202 if notification else 200, response.text)
        if notification:
            return None, session
        if 'text/event-stream' in response.headers.get('content-type', ''):
            messages = [json.loads(line[5:].strip()) for line in response.text.splitlines() if line.startswith('data:')]
            message = next(item for item in messages if item.get('id') == body['id'])
        else:
            message = response.json()
        self.assertNotIn('error', message, message)
        return message['result'], response.headers.get('mcp-session-id', session)

    async def initialize(self, token=None):
        result, session = await self.rpc('initialize', {'protocolVersion': '2025-03-26',
            'capabilities': {}, 'clientInfo': {'name': 'synthetic-parity', 'version': '1'}}, token=token)
        self.assertIn('tools', result['capabilities'])
        await self.rpc('notifications/initialized', {}, token=token, session=session, notification=True)
        return session

    async def tool(self, name, arguments, *, token=None, session=None):
        result, _ = await self.rpc('tools/call', {'name': name, 'arguments': arguments}, token=token, session=session)
        self.assertFalse(result.get('isError', False), result)
        # Both JSON and SSE are valid MCP transports; tool text is JSON in both servers.
        blocks = [block['text'] for block in result['content'] if block['type'] == 'text']
        return [json.loads(value) for value in blocks]

    async def test_protocol_discovery_tools_and_same_token_web_access(self):
        metadata = await self.wire.get(self.gateway.mcp_url + '/.well-known/oauth-protected-resource/mcp')
        self.assertEqual(metadata.json()['resource'], self.resource)
        self.assertEqual(metadata.json()['authorization_servers'], [self.issuer.url])
        self.assertIn('email', metadata.json()['scopes_supported'])
        session = await self.initialize()
        result, _ = await self.rpc('tools/list', {}, session=session)
        names = {tool['name'] for tool in result['tools']}
        self.assertTrue({'get_accounts', 'get_transactions', 'create_category', 'get_categories'} <= names)
        response = await self.wire.get(self.gateway.app_url + '/api/accounts', headers={'Authorization': f'Bearer {self.token}'})
        self.assertEqual(response.status_code, 200, response.text)
        blocks = await self.tool('get_accounts', {}, session=session)
        accounts = blocks[0] if len(blocks) == 1 and isinstance(blocks[0], list) else blocks
        self.assertEqual(accounts, response.json())
        self.assertEqual(accounts[0]['id'], self.account_id)
        self.assertEqual(metadata.headers['x-content-type-options'], 'nosniff')

    async def test_existing_numeric_money_tool_arguments_remain_accepted(self):
        session = await self.initialize()
        category = (await self.tool('create_category', {
            'name': 'Numeric tool budget', 'month': self.month, 'budget': 42.5,
        }, session=session))[0]
        self.assertEqual(category['budget'], '42.50')
        await self.tool('update_category', {'category_id': category['id'], 'budget': 19.25}, session=session)
        response = await self.wire.get(self.gateway.app_url + '/api/categories', params={'month': self.month},
                                       headers={'Authorization': f'Bearer {self.token}'})
        self.assertEqual(response.status_code, 200, response.text)
        updated = next(row for row in response.json() if row['id'] == category['id'])
        self.assertEqual(updated['budget'], '19.25')
        other = (await self.tool('create_category', {
            'name': 'String tool budget', 'month': self.month, 'budget': '20.50',
        }, session=session))[0]
        self.assertEqual(other['budget'], '20.50')
        transaction = await self.transaction('30')
        await self.tool('split_expense', {'expense_id': transaction, 'splits': [
            {'category_id': category['id'], 'amount': 15.25},
            {'category_id': other['id'], 'amount': '14.75'},
        ]}, session=session)
        splits = await self.db.fetch('SELECT category_id,amount::text AS amount FROM expense_splits '
                                    'WHERE transaction_id=$1 ORDER BY category_id', transaction)
        self.assertEqual([(row['category_id'], row['amount']) for row in splits],
                         [(category['id'], '15.25'), (other['id'], '14.75')])

    async def test_missing_invalid_expired_and_wrong_claims_are_denied(self):
        wrong_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        bad_signature = jwt.encode(jwt.decode(self.token, options={'verify_signature': False}),
            wrong_key, algorithm='RS256', headers={'kid': 'synthetic-key'})
        tokens = [None, 'not-a-token', self.signed_token(self.owner, exp=int(time.time()) - 120),
                  bad_signature, self.signed_token(self.owner, iss='https://wrong.example.test'),
                  self.signed_token(self.owner, aud='https://wrong.example.test/mcp'),
                  self.signed_token(self.owner, scope='profile'),
                  self.signed_token('not-allowed@example.test')]
        for token in tokens:
            with self.subTest(token_kind=tokens.index(token)):
                headers = {'Accept': 'application/json, text/event-stream'}
                if token:
                    headers['Authorization'] = f'Bearer {token}'
                mcp = await self.wire.post(self.resource, headers=headers,
                    json={'jsonrpc': '2.0', 'id': 1, 'method': 'tools/list', 'params': {}})
                self.assertEqual(mcp.status_code, 401, mcp.text)
                self.assertIn('resource_metadata=', mcp.headers.get('www-authenticate', ''))
                api = await self.wire.get(self.gateway.app_url + '/api/accounts', headers=headers)
                self.assertEqual(api.status_code, 401, api.text)

    async def test_two_signed_owners_keep_reads_and_writes_isolated(self):
        session = await self.initialize()
        created = (await self.tool('create_category', {'name': 'Owner one only', 'month': self.month}, session=session))[0]
        second_token = self.signed_token(self.other_owner)
        second_session = await self.initialize(second_token)
        second = (await self.tool('create_category', {'name': 'Owner two only', 'month': self.month},
                                  token=second_token, session=second_session))[0]
        self.assertEqual(created['name'], 'Owner one only')
        self.assertEqual(second['name'], 'Owner two only')
        for token, own, other in [(self.token, 'Owner one only', 'Owner two only'),
                                   (second_token, 'Owner two only', 'Owner one only')]:
            blocks = await self.tool('get_categories', {'month': self.month}, token=token,
                                     session=session if token == self.token else second_session)
            categories = blocks[0] if len(blocks) == 1 and isinstance(blocks[0], list) else blocks
            self.assertIn(own, [row['name'] for row in categories])
            self.assertNotIn(other, [row['name'] for row in categories])
        second_accounts = await self.wire.get(self.gateway.app_url + '/api/accounts',
                                             headers={'Authorization': f'Bearer {second_token}'})
        self.assertEqual(second_accounts.status_code, 200)
        self.assertEqual(second_accounts.json(), [])

    async def test_gateway_rejects_untrusted_host_origin_and_cross_site_calls(self):
        allowed = await self.wire.get(self.gateway.mcp_url + '/.well-known/oauth-protected-resource/mcp',
                                      headers={'Origin': self.gateway.mcp_url})
        self.assertEqual(allowed.status_code, 200, allowed.text)
        for headers in [{'Host': 'evil.example.test'}, {'Origin': 'https://evil.example.test'},
                        {'Sec-Fetch-Site': 'cross-site', 'Sec-Fetch-Mode': 'cors', 'Sec-Fetch-Dest': 'empty'}]:
            with self.subTest(headers=headers):
                response = await self.wire.post(self.resource,
                    headers={'Authorization': f'Bearer {self.token}', **headers},
                    json={'jsonrpc': '2.0', 'id': 1, 'method': 'tools/list', 'params': {}})
                self.assertEqual(response.status_code, 403, response.text)
