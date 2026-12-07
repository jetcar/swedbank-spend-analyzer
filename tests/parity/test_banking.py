"""Provider imports through HTTP, with no application imports or mocks."""
import asyncio
from datetime import datetime, timezone
import json
import os

from parity.fake_bank import FakeBank, booked_transfer, pending_card
from parity.support import ParityCase


class BankingParityTest(ParityCase):
    async def asyncSetUp(self):
        await super().asyncSetUp()
        account_uid = await self.db.fetchval(
            'SELECT bank_account_id FROM accounts WHERE id=$1', self.account_id)
        self.bank = FakeBank(account_uid)
        self.addAsyncCleanup(asyncio.to_thread, self.bank.close)
        await self.stop_backend()
        self.environment.update({"ENABLE_BANKING_API_URL": self.bank.url,
            "ENABLE_BANKING_APP_ID": "synthetic-parity-app",
            "ENABLE_BANKING_PRIVATE_KEY_PATH": self.bank.key_path})
        await self.start_backend()

    async def import_pages(self, *pages):
        self.bank.pages = list(pages)
        self.bank.fail_page = None
        return await self.request("POST", "/api/sync")

    async def rows(self):
        return await self.db.fetch("SELECT * FROM transactions WHERE account_id=$1 ORDER BY id", self.account_id)

    async def balance(self):
        rows = await self.request("GET", "/api/accounts")
        return next(row["balance"] for row in rows if row["id"] == self.account_id)

    async def test_later_pending_variant_preserves_date_category_split_and_balance(self):
        first = pending_card("OST 547025******6630 06.11.26 19:25 55.14 EUR (076214) RAPINA KONSUM RAPINA LINN 000EE")
        later = pending_card("Intressivaba kuni 11.12.2026; 547025******6630 06.11.26 RAPINA KONSUM 64505 RAPINA LINN", "2026-11-09")
        category = await self.request("POST", "/api/categories",
            {"name": "Synthetic village", "month": "2026-11", "budget": "100"})
        self.assertEqual(await self.import_pages([first]), {"accounts": 1, "transactions_imported": 1})
        first_id = (await self.rows())[0]["id"]
        await self.db.execute("UPDATE transactions SET category_id=$1 WHERE id=$2", category["id"], first_id)
        await self.db.execute("INSERT INTO expense_splits(transaction_id,category_id,amount) VALUES($1,$2,55.14)", first_id, category["id"])
        self.assertEqual(await self.balance(), "944.86")
        self.assertEqual(await self.import_pages([later]), {"accounts": 1, "transactions_imported": 0})
        rows = await self.rows()
        self.assertEqual(len(rows), 1)
        self.assertEqual((rows[0]["id"], rows[0]["category_id"]), (first_id, category["id"]))
        self.assertEqual(rows[0]["value_date"], datetime(2026, 11, 6, tzinfo=timezone.utc))
        self.assertEqual(json.loads(rows[0]["raw_data"])["value_date"], "2026-11-06")
        self.assertIn("Intressivaba", rows[0]["description"])
        split = await self.db.fetchrow("SELECT transaction_id,category_id,amount FROM expense_splits")
        self.assertEqual((split["transaction_id"], split["category_id"], str(split["amount"])), (first_id, category["id"], "55.14"))
        self.assertEqual(await self.balance(), "944.86")

    async def test_pending_cash_becomes_booked_without_double_charge_or_date_change(self):
        pending = pending_card("SULARAHA 516737******4480 08.11.26 12:33 50.00 EUR (595992) Santex RAEPINA 65EE", "2026-11-08", "50.00")
        booked = {**pending, "entry_reference": "2026111002478109-1", "status": "BOOK",
            "booking_date": "2026-11-10", "transaction_date": "2026-11-08", "value_date": "2026-11-10",
            "remittance_information": ["516737******4480 08.11.26 Santex 64505 RAEPINA"]}
        self.assertEqual((await self.import_pages([pending]))["transactions_imported"], 1)
        first_id = (await self.rows())[0]["id"]
        self.assertEqual(await self.balance(), "950.00")
        for _ in range(2):
            self.assertEqual((await self.import_pages([booked]))["transactions_imported"], 0)
            rows = await self.rows()
            self.assertEqual(len(rows), 1)
            row = rows[0]
            self.assertEqual(row["id"], first_id)
            self.assertEqual(row["external_id"], booked["entry_reference"])
            self.assertEqual(json.loads(row["raw_data"])["status"], "BOOK")
            self.assertEqual(row["booking_date"], datetime(2026, 11, 8, tzinfo=timezone.utc))
            self.assertEqual(row["value_date"], datetime(2026, 11, 8, tzinfo=timezone.utc))
            self.assertEqual(await self.balance(), "950.00")

    async def test_different_cards_and_amounts_do_not_merge(self):
        first = pending_card("OST 547025******6630 06.11.26 19:25 55.14 EUR (076214) RAPINA KONSUM RAPINA LINN 000EE")
        different_card = pending_card("Intressivaba kuni 11.12.2026; 547025******7788 06.11.26 RAPINA KONSUM 64505 RAPINA LINN", "2026-11-09")
        different_amount = pending_card("Intressivaba kuni 11.12.2026; 547025******6630 06.11.26 RAPINA KONSUM 64505 RAPINA LINN", "2026-11-09", "55.15")
        for raw in (first, different_card, different_amount):
            self.assertEqual((await self.import_pages([raw]))["transactions_imported"], 1)
        self.assertEqual(len(await self.rows()), 3)
        self.assertEqual(await self.balance(), "834.57")
        self.assertEqual((await self.import_pages([first, different_card, different_amount]))["transactions_imported"], 0)
        self.assertEqual(len(await self.rows()), 3)
        self.assertEqual(await self.balance(), "834.57")

    async def test_all_pages_import_and_reimport_is_idempotent(self):
        pages = ([booked_transfer("page-one", "10.00")],
            [booked_transfer("page-two", "20.00"), booked_transfer("page-three", "30.00")])
        self.assertEqual(await self.import_pages(*pages), {"accounts": 1, "transactions_imported": 3})
        ids = [row["id"] for row in await self.rows()]
        self.assertEqual(await self.balance(), "940.00")
        self.assertEqual(await self.import_pages(*pages), {"accounts": 1, "transactions_imported": 0})
        self.assertEqual([row["id"] for row in await self.rows()], ids)
        self.assertEqual(await self.balance(), "940.00")
        self.assertEqual([query.get("continuation_key", [None])[0] for _, query in self.bank.requests], [None, "1", None, "1"])

    async def test_empty_longest_page_falls_back_to_the_default_strategy(self):
        self.bank.empty_longest_page = True
        self.assertEqual(await self.import_pages([booked_transfer("fallback", "10.00")]),
            {"accounts": 1, "transactions_imported": 1})
        self.assertTrue(any(query.get("strategy") == ["longest"] for _, query in self.bank.requests))
        if os.environ.get("PARITY_BACKEND") == "rust":
            self.assertTrue(any("strategy" not in query for _, query in self.bank.requests))
        self.assertEqual(await self.balance(), "990.00")

    async def test_failed_second_page_preserves_last_success_and_committed_first_page(self):
        self.assertIsNone((await self.request("GET", "/api/sync"))["last_success_at"])
        # Python timestamps on the host; Rust timestamps in PostgreSQL. Docker's
        # clock can differ from the host, so bound both without a fixed tolerance.
        before = min(datetime.now(timezone.utc), await self.db.fetchval("SELECT clock_timestamp()"))
        await self.import_pages([booked_transfer("initial", "10.00")])
        saved = (await self.request("GET", "/api/sync"))["last_success_at"]
        self.assertIsNotNone(saved)
        self.assertGreaterEqual(datetime.fromisoformat(saved), before)
        after = max(datetime.now(timezone.utc), await self.db.fetchval("SELECT clock_timestamp()"))
        self.assertLessEqual(datetime.fromisoformat(saved), after)
        self.bank.pages = [[booked_transfer("committed-page", "20.00")], [booked_transfer("failed-page", "30.00")]]
        self.bank.fail_page = 1
        await self.request("POST", "/api/sync", status=502)
        self.assertEqual((await self.request("GET", "/api/sync"))["last_success_at"], saved)
        self.assertEqual({row["external_id"] for row in await self.rows()}, {"initial", "committed-page"})
        self.assertEqual(await self.balance(), "970.00")
