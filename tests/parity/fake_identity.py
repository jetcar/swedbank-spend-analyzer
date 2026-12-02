"""Synthetic OIDC issuer and HTTPS loopback proxy for browser cookie contracts."""
from datetime import datetime, timedelta, timezone
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import ipaddress
import json
import ssl
import tempfile
from threading import Thread
import time
from urllib.parse import parse_qs

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.x509.oid import NameOID
import jwt


def retained_file(contents, suffix):
    with tempfile.NamedTemporaryFile(prefix="bank-parity-synthetic-", suffix=suffix, delete=False) as file:
        file.write(contents)
        return file.name


class LocalServer:
    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=5)

    def start(self):
        self.thread = Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()


class FakeIdentity(LocalServer):
    def __init__(self, owner):
        self.owner = owner
        self.codes = {}
        self.token_requests = []
        self.bank_states = []
        self.bank_authorization_url = 'https://127.0.0.1'
        self.key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        self.key_path = retained_file(self.key.private_bytes(serialization.Encoding.PEM,
            serialization.PrivateFormat.PKCS8, serialization.NoEncryption()), ".pem")
        public = json.loads(jwt.algorithms.RSAAlgorithm.to_jwk(self.key.public_key()))
        public.update({"kid": "synthetic-key", "use": "sig", "alg": "RS256"})
        fixture = self

        class Handler(BaseHTTPRequestHandler):
            def reply(self, status, payload):
                body = json.dumps(payload).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                self.reply(200, {"keys": [public]}) if self.path == "/jwks" else self.reply(404, {})

            def do_POST(self):
                raw = self.rfile.read(int(self.headers.get("Content-Length", "0")))
                if self.path == "/bank/auth":
                    state = json.loads(raw)["state"]
                    fixture.bank_states.append(state)
                    self.reply(200, {"url": f"{fixture.bank_authorization_url}/bank/authorize?state={state}"})
                    return
                if self.path != "/token":
                    self.reply(404, {})
                    return
                data = parse_qs(raw.decode())
                fixture.token_requests.append(data)
                overrides = fixture.codes.get(data.get("code", [""])[0])
                if overrides is None:
                    self.reply(400, {"error": "invalid_grant"})
                    return
                now = int(time.time())
                claims = {"sub": "synthetic-subject", "iss": fixture.url,
                    "aud": "synthetic-client", "iat": now, "exp": now + 300,
                    "email": fixture.owner, **overrides}
                token = jwt.encode(claims, fixture.key, algorithm="RS256", headers={"kid": "synthetic-key"})
                self.reply(200, {"id_token": token, "token_type": "Bearer"})

            def log_message(self, *_args):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        self.start()


class HttpsProxy(LocalServer):
    def __init__(self, backend_port):
        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                connection = HTTPConnection("127.0.0.1", backend_port, timeout=20)
                try:
                    headers = {key: value for key, value in self.headers.items()
                               if key.lower() not in {"connection", "accept-encoding"}}
                    headers["X-Forwarded-Proto"] = "https"
                    connection.request("GET", self.path, headers=headers)
                    response = connection.getresponse()
                    body = response.read()
                    self.send_response(response.status)
                    for key, value in response.getheaders():
                        if key.lower() not in {"transfer-encoding", "connection", "content-length"}:
                            self.send_header(key, value)
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)
                finally:
                    connection.close()

            def log_message(self, *_args):
                pass

        key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        subject = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "Synthetic loopback parity")])
        now = datetime.now(timezone.utc)
        cert = (x509.CertificateBuilder().subject_name(subject).issuer_name(subject)
            .public_key(key.public_key()).serial_number(x509.random_serial_number())
            .not_valid_before(now - timedelta(minutes=1)).not_valid_after(now + timedelta(days=1))
            .add_extension(x509.SubjectAlternativeName([x509.IPAddress(ipaddress.ip_address("127.0.0.1"))]), False)
            .sign(key, hashes.SHA256()))
        key_path = retained_file(key.private_bytes(serialization.Encoding.PEM,
            serialization.PrivateFormat.PKCS8, serialization.NoEncryption()), ".pem")
        cert_path = retained_file(cert.public_bytes(serialization.Encoding.PEM), ".crt")
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert_path, key_path)
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.socket = context.wrap_socket(self.server.socket, server_side=True)
        self.url = f"https://127.0.0.1:{self.server.server_port}"
        self.start()
