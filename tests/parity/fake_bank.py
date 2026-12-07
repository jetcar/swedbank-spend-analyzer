"""Loopback Enable Banking stand-in with synthetic credentials and payments."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import tempfile
from threading import Thread
from urllib.parse import parse_qs, urlsplit

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import rsa


class FakeBank:
    def __init__(self, account_uid):
        self.transaction_path = f'/accounts/{account_uid}/transactions'
        self.pages = [[]]
        self.fail_page = None
        self.empty_longest_page = False
        self.requests = []
        fixture = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                parsed = urlsplit(self.path)
                query = parse_qs(parsed.query)
                fixture.requests.append((parsed.path, query))
                if parsed.path != fixture.transaction_path:
                    status, payload = 404, {"error": "Unknown synthetic endpoint"}
                elif not self.headers.get("Authorization", "").startswith("Bearer "):
                    status, payload = 401, {"error": "Missing synthetic authentication"}
                elif query.get("continuation_key") == ["stuck"]:
                    status, payload = 200, {"transactions": fixture.pages[0]}
                elif fixture.empty_longest_page and query.get("strategy") == ["longest"]:
                    status, payload = 200, {"transactions": [], "continuation_key": "stuck"}
                else:
                    page = int(query.get("continuation_key", ["0"])[0])
                    if page == fixture.fail_page:
                        status, payload = 502, {"error": "Synthetic failed page"}
                    elif page >= len(fixture.pages):
                        status, payload = 400, {"error": "Unknown synthetic page"}
                    else:
                        status, payload = 200, {"transactions": fixture.pages[page]}
                        if page + 1 < len(fixture.pages):
                            payload["continuation_key"] = str(page + 1)
                body = json.dumps(payload).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_args):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        private_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        # Retain this generated fixture, never read or replace an existing key.
        with tempfile.NamedTemporaryFile(prefix="bank-parity-synthetic-", suffix=".pem", delete=False) as key:
            key.write(private_key.private_bytes(serialization.Encoding.PEM,
                serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
            self.key_path = key.name

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=5)


def pending_card(remittance, value_date="2026-11-06", amount="55.14"):
    return {"entry_reference": None, "transaction_id": None, "status": "PDNG",
            "booking_date": None, "transaction_date": None, "value_date": value_date,
            "credit_debit_indicator": "DBIT",
            "transaction_amount": {"amount": amount, "currency": "EUR"},
            "remittance_information": [remittance]}


def booked_transfer(reference, amount="10.00"):
    return {"entry_reference": reference, "transaction_id": None, "status": "BOOK",
            "booking_date": "2026-11-10", "transaction_date": "2026-11-10",
            "value_date": "2026-11-10", "credit_debit_indicator": "DBIT",
            "transaction_amount": {"amount": amount, "currency": "EUR"},
            "remittance_information": [f"Synthetic invoice {reference}"]}
