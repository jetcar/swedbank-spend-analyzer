"""One shared real-browser workflow; only the identity provider is synthetic."""
import asyncio
from datetime import datetime
import os
import subprocess
from zoneinfo import ZoneInfo

from parity.fake_identity import FakeIdentity, HttpsProxy
from parity.support import ParityCase, ROOT


class BrowserParityTest(ParityCase):
    async def test_login_category_rule_account_plan_and_reload(self):
        self.month = datetime.now(ZoneInfo('Europe/Tallinn')).strftime('%Y-%m')
        transaction = await self.transaction()
        await self.db.execute("UPDATE transactions SET description='CUBE CAFE synthetic' WHERE id=$1", transaction)
        identity = FakeIdentity(self.owner, auto_authorize=True)
        self.addAsyncCleanup(asyncio.to_thread, identity.close)
        proxy = HttpsProxy(self.port)
        self.addAsyncCleanup(asyncio.to_thread, proxy.close)
        await self.stop_backend()
        self.environment.update({
            'PASSI_AUTH_ENABLED': '1', 'PASSI_ALLOWED_EMAILS': self.owner,
            'PASSI_CLIENT_ID': 'synthetic-client', 'PASSI_CLIENT_SECRET': 'synthetic-secret',
            'PASSI_ISSUER': identity.url, 'PASSI_AUTHORIZATION_ENDPOINT': identity.url + '/authorize',
            'PASSI_TOKEN_ENDPOINT': identity.url + '/token', 'PASSI_JWKS_ENDPOINT': identity.url + '/jwks',
            'PASSI_REDIRECT_URI': proxy.url + '/auth/callback', 'APP_PUBLIC_URL': proxy.url,
        })
        await self.start_backend()
        result = await asyncio.to_thread(subprocess.run,
            ['node', 'tests/parity/browser-flow.mjs'], cwd=ROOT,
            env={**os.environ, 'PARITY_BROWSER_URL': proxy.url, 'PARITY_BROWSER_MONTH': self.month,
                 'PARITY_BROWSER_ACCOUNT': str(self.account_id), 'PARITY_BROWSER_TRANSACTION': str(transaction)},
            capture_output=True, text=True, encoding='utf-8', timeout=180)
        self.assertEqual(result.returncode, 0, result.stdout + '\n' + result.stderr)
        self.assertTrue(identity.token_requests, 'The browser must complete a real callback exchange')
        self.assertEqual(await self.db.fetchval('SELECT custom_name FROM accounts WHERE id=$1', self.account_id), 'Daily account')
        category = await self.db.fetchrow("SELECT id,budget_period FROM categories WHERE name='Work lunch'")
        self.assertIsNotNone(category)
        self.assertEqual(category['budget_period'], 'day')
        self.assertEqual(await self.db.fetchval('SELECT category_id FROM transactions WHERE id=$1', transaction), category['id'])
