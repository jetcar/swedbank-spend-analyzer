"""Real OIDC callbacks, durable sessions and browser bindings on synthetic servers."""
import asyncio
import base64
import hashlib
from http.cookies import SimpleCookie
from urllib.parse import parse_qs, urlsplit

import httpx

from parity.fake_identity import FakeIdentity, HttpsProxy
from parity.support import ParityCase


class AuthorizationParityTest(ParityCase):
    async def asyncSetUp(self):
        await super().asyncSetUp()
        self.identity = FakeIdentity(self.owner)
        self.addAsyncCleanup(asyncio.to_thread, self.identity.close)
        self.proxy = HttpsProxy(self.port)
        self.identity.bank_authorization_url = self.proxy.url
        self.addAsyncCleanup(asyncio.to_thread, self.proxy.close)
        await self.stop_backend()
        self.environment.update({"PASSI_AUTH_ENABLED": "1", "PASSI_ALLOWED_EMAILS": self.owner,
            "PASSI_CLIENT_ID": "synthetic-client", "PASSI_CLIENT_SECRET": "synthetic-secret",
            "PASSI_ISSUER": self.identity.url, "PASSI_AUTHORIZATION_ENDPOINT": self.identity.url + "/authorize",
            "PASSI_TOKEN_ENDPOINT": self.identity.url + "/token", "PASSI_JWKS_ENDPOINT": self.identity.url + "/jwks",
            "PASSI_REDIRECT_URI": self.proxy.url + "/auth/callback", "APP_PUBLIC_URL": self.proxy.url,
            "ENABLE_BANKING_API_URL": self.identity.url + "/bank", "ENABLE_BANKING_APP_ID": "synthetic-bank",
            "ENABLE_BANKING_PRIVATE_KEY_PATH": self.identity.key_path})
        await self.start_backend()
        # Certificate verification is disabled only for this generated loopback certificate.
        self.browser = httpx.AsyncClient(base_url=self.proxy.url, verify=False, trust_env=False, timeout=20)
        self.addAsyncCleanup(self.browser.aclose)

    async def begin(self, remember=False, return_url="/"):
        response = await self.browser.get("/auth/start", params={"remember_device": str(remember).lower(), "return_url": return_url})
        self.assertIn(response.status_code, (302, 303, 307))
        location = urlsplit(response.headers["location"])
        self.assertEqual(location.netloc, urlsplit(self.identity.url).netloc)
        query = parse_qs(location.query)
        self.assertEqual(query["code_challenge_method"], ["S256"])
        self.assertEqual(query["client_id"], ["synthetic-client"])
        return query

    async def login(self, remember=False):
        query = await self.begin(remember, "/?signed_in=1")
        self.identity.codes["valid"] = {"nonce": query["nonce"][0]}
        response = await self.browser.get("/auth/callback", params={"code": "valid", "state": query["state"][0]})
        self.assertIn(response.status_code, (302, 303, 307), response.text)
        self.assertEqual(response.headers["location"], "/?signed_in=1")
        request = self.identity.token_requests[-1]
        challenge = base64.urlsafe_b64encode(hashlib.sha256(request["code_verifier"][0].encode()).digest()).rstrip(b"=").decode()
        self.assertEqual(challenge, query["code_challenge"][0])
        return response

    async def test_login_without_email_verified_claim_and_secure_session_cookie(self):
        self.assertEqual((await self.browser.get("/api/accounts")).status_code, 401)
        response = await self.login()
        cookie = SimpleCookie()
        cookie.load(response.headers["set-cookie"])
        self.assertEqual(len(cookie), 1)
        session = next(iter(cookie.values()))
        self.assertTrue(session["secure"])
        self.assertTrue(session["httponly"])
        self.assertEqual(session["samesite"].lower(), "lax")
        self.assertEqual(session["path"], "/")
        self.assertEqual(session["max-age"], "")
        self.assertEqual(session["expires"], "")
        status = await self.browser.get("/auth/status")
        self.assertEqual((status.json()["enabled"], status.json()["authenticated"]), (True, True))
        self.assertEqual((await self.browser.get("/api/accounts")).status_code, 200)

    async def test_wrong_nonce_rejected_and_callback_state_cannot_be_replayed(self):
        query = await self.begin()
        self.identity.codes["wrong"] = {"nonce": "wrong-nonce"}
        params = {"code": "wrong", "state": query["state"][0]}
        self.assertEqual((await self.browser.get("/auth/callback", params=params)).status_code, 401)
        self.identity.codes["wrong"] = {"nonce": query["nonce"][0]}
        self.assertEqual((await self.browser.get("/auth/callback", params=params)).status_code, 400)
        self.assertEqual(len(self.identity.token_requests), 1)
        self.assertEqual((await self.browser.get("/api/accounts")).status_code, 401)

    async def test_remembered_session_survives_restart_and_logout_revokes_copied_cookie(self):
        response = await self.login(remember=True)
        cookie = SimpleCookie()
        cookie.load(response.headers["set-cookie"])
        self.assertEqual(len(cookie), 1)
        session = next(iter(cookie.values()))
        self.assertGreater(int(session["max-age"]), 29 * 24 * 60 * 60)
        copied = f"{session.key}={session.value}"
        await self.stop_backend()
        await self.start_backend()
        self.assertEqual((await self.browser.get("/api/accounts")).status_code, 200)
        self.assertIn((await self.browser.get("/auth/logout")).status_code, (302, 303, 307))
        await self.stop_backend()
        await self.start_backend()
        async with httpx.AsyncClient(base_url=self.proxy.url, verify=False, trust_env=False) as replay:
            response = await replay.get("/api/accounts", headers={"Cookie": copied})
        self.assertEqual(response.status_code, 401)

    async def test_signed_token_for_disallowed_email_does_not_create_session(self):
        query = await self.begin()
        self.identity.codes["disallowed"] = {"nonce": query["nonce"][0], "email": "other@example.test"}
        response = await self.browser.get("/auth/callback", params={"code": "disallowed", "state": query["state"][0]})
        self.assertEqual(response.status_code, 403)
        self.assertEqual((await self.browser.get("/api/accounts")).status_code, 401)

    async def test_bank_callback_requires_browser_binding_and_denial_consumes_state(self):
        await self.login()
        response = await self.browser.get("/connect")
        self.assertIn(response.status_code, (302, 303, 307), response.text)
        state = self.identity.bank_states[-1]
        async with httpx.AsyncClient(base_url=self.proxy.url, verify=False, trust_env=False) as other:
            denied = await other.get("/callback", params={"state": state, "error": "access_denied"})
        self.assertEqual(denied.status_code, 400)
        self.assertTrue(await self.db.fetchval("SELECT EXISTS(SELECT 1 FROM control.pending_bank_authorizations WHERE state=$1)", state))
        denied = await self.browser.get("/callback", params={"state": state, "error": "access_denied"})
        self.assertEqual(denied.status_code, 400)
        self.assertFalse(await self.db.fetchval("SELECT EXISTS(SELECT 1 FROM control.pending_bank_authorizations WHERE state=$1)", state))
        replay = await self.browser.get("/callback", params={"state": state, "code": "unused"})
        self.assertEqual(replay.status_code, 400)
