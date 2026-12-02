"""The same public forecast contract runs against Python and Rust servers."""

from datetime import datetime, timezone

from parity.support import ParityCase


class PlanningParityTest(ParityCase):
    async def test_cash_balance_and_remaining_plan_are_independent(self):
        food = await self.category(budget="100.10")
        salary = await self.category("Salary", "-2000")
        await self.transaction("30.05", food)
        await self.transaction("500", salary, direction="CRDT")
        await self.transaction("10", excluded=True)
        await self.item("Gift", "40", "CRDT")
        await self.item("Repair", "20")
        plan = await self.plan()
        self.assertFalse(plan["is_current_month"])
        self.assertEqual(plan["totals"], [{
            "currency": "EUR", "balance": "1459.95", "expected_income": "1540.00",
            "expected_expense": "90.05", "closing_balance": None,
        }])
        row = next(row for row in plan["categories"] if row["id"] == food)
        self.assertEqual((row["budget"], row["actual"], row["remaining"]),
                         ("100.10", "30.05", "70.05"))

    async def test_payment_status_budget_overrun_and_disabled_category(self):
        electricity = await self.category("Electricity", "160", forecast_mode="payment")
        food = await self.category("Food", "20")
        disabled = await self.category("Disabled", "900", enabled=False)
        await self.transaction("145", electricity)
        await self.transaction("30", food)
        rows = {row["id"]: row for row in (await self.plan())["categories"]}
        for category_id in (electricity, food, disabled):
            self.assertEqual(rows[category_id]["remaining"], "0.00")
        for status, expected in (("open", "15.00"), ("closed", "0.00")):
            await self.request("PATCH", f"/api/categories/{electricity}",
                               {"payment_status": status})
            rows = {row["id"]: row for row in (await self.plan())["categories"]}
            self.assertEqual(rows[electricity]["remaining"], expected)

    async def test_month_copy_keeps_settings_resets_status_and_does_not_copy_items(self):
        await self.category("Loan", "150", forecast_mode="payment", currency="USD",
                            payment_status="closed", budget_period="week")
        await self.item()
        plan = await self.plan("2098-07")
        row = next(row for row in plan["categories"] if row["name"] == "Loan")
        fields = ("name", "budget", "budget_period", "monthly_budget", "available_budget",
                  "forecast_budget", "currency", "forecast_mode", "payment_status", "remaining")
        self.assertEqual(tuple(row[field] for field in fields),
                         ("Loan", "150.00", "week", "664.29", "0.00", "664.29",
                          "USD", "payment", "auto", "664.29"))
        self.assertEqual(plan["items"], [])

    async def test_future_daily_and_weekly_budgets_include_full_month(self):
        daily = await self.category("Meals", "10", budget_period="day")
        weekly = await self.category("Travel", "70", budget_period="week")
        await self.transaction("180", daily)
        rows = {row["id"]: row for row in (await self.plan())["categories"]}
        fields = ("actual", "available_budget", "monthly_budget", "forecast_budget", "remaining")
        self.assertEqual(tuple(rows[daily][field] for field in fields),
                         ("180.00", "0.00", "300.00", "480.00", "300.00"))
        self.assertEqual(tuple(rows[weekly][field] for field in fields),
                         ("0.00", "0.00", "300.00", "300.00", "300.00"))
        self.assertEqual((await self.plan())["totals"][0]["expected_expense"], "600.00")

    async def test_splits_reserved_once_and_item_delete_releases_allocations(self):
        food = await self.category("Food", "100")
        home = await self.category("Home", "100")
        transaction_id = await self.transaction("60", food)
        await self.db.execute(
            "INSERT INTO expense_splits(transaction_id,category_id,amount) "
            "VALUES($1,$2,20),($1,$3,40)", transaction_id, food, home)
        rows = {row["id"]: row for row in (await self.plan())["categories"]}
        self.assertEqual((rows[food]["actual"], rows[home]["actual"]), ("20.00", "40.00"))
        item = await self.item(amount="75", transaction_ids=[transaction_id])
        self.assertEqual((item["actual"], item["remaining"]), ("60.00", "0.00"))
        plan = await self.plan()
        rows = {row["id"]: row for row in plan["categories"]}
        self.assertEqual((rows[food]["actual"], rows[home]["actual"]), ("0.00", "0.00"))
        self.assertEqual(plan["totals"][0]["expected_expense"], "200.00")
        deleted = await self.request("DELETE", f'/api/plan/items/{item["id"]}')
        self.assertEqual(deleted, {"id": item["id"], "deleted": True})
        self.assertEqual((await self.plan())["totals"][0]["expected_expense"], "140.00")

    async def test_partial_links_conflicts_and_released_links(self):
        first = await self.transaction("20")
        second = await self.transaction("30")
        item = await self.item(amount="100", transaction_ids=[second, first], payment_status="open")
        self.assertEqual(item["transaction_ids"], sorted([first, second]))
        self.assertEqual((item["actual"], item["remaining"]), ("50.00", "50.00"))
        await self.request("POST", "/api/plan/items", {
            "name": "Duplicate", "month": self.month, "amount": "20", "direction": "DBIT",
            "currency": "EUR", "transaction_ids": [first],
        }, status=409)
        changed = await self.request("PATCH", f'/api/plan/items/{item["id"]}',
                                     {"transaction_ids": [second], "payment_status": "closed"})
        self.assertEqual((changed["actual"], changed["remaining"]), ("30.00", "0.00"))
        self.assertEqual((await self.item(transaction_ids=[first]))["actual"], "20.00")

    async def test_income_links_and_recurring_income_use_remaining_only(self):
        salary = await self.category("Salary", "-1500", forecast_mode="payment")
        await self.transaction("1400", salary, direction="CRDT")
        gift = await self.transaction("20", direction="CRDT")
        item = await self.item("Gift", "50", "CRDT", transaction_ids=[gift], payment_status="open")
        self.assertEqual((item["actual"], item["remaining"]), ("20.00", "30.00"))
        plan = await self.plan()
        row = next(row for row in plan["categories"] if row["id"] == salary)
        self.assertEqual(row["remaining"], "0.00")
        self.assertEqual(plan["totals"][0]["balance"], "2420.00")
        self.assertEqual(plan["totals"][0]["expected_income"], "30.00")
        changed = await self.request("PATCH", f'/api/plan/items/{item["id"]}', {"payment_status": "auto"})
        self.assertEqual(changed["remaining"], "0.00")

    async def test_invalid_link_matrix_is_rejected_without_persisting_items(self):
        untracked = await self.account(monitored=False)
        foreign = await self.account()
        await self.db.execute(
            "UPDATE bank_sessions SET owner_id='other-owner' "
            "WHERE id=(SELECT session_id FROM accounts WHERE id=$1)", foreign)
        invalid_ids = {
            "excluded": await self.transaction(excluded=True),
            "untracked": await self.transaction(account=untracked),
            "foreign": await self.transaction(account=foreign),
            "wrong_month": await self.transaction(month="2098-05"),
            "wrong_currency": await self.transaction(currency="USD"),
            "wrong_direction": await self.transaction(direction="CRDT"),
            "zero": await self.transaction(amount="0"),
            "negative": await self.transaction(amount="-10"),
            "missing": 2147483647,
        }
        for reason, transaction_id in invalid_ids.items():
            with self.subTest(reason=reason):
                await self.request("POST", "/api/plan/items", {
                    "name": "Invalid", "month": self.month, "amount": "10", "direction": "DBIT",
                    "currency": "EUR", "transaction_ids": [transaction_id],
                }, status=400)
        self.assertEqual((await self.plan())["items"], [])

    async def test_invalid_payloads_and_immutable_month(self):
        for invalid in ({"name": " "}, {"amount": "NaN"}, {"amount": "-1"},
                        {"amount": "0.001"}, {"currency": "EURO"},
                        {"payment_status": "yes"}, {"transaction_ids": [1, 1]}):
            with self.subTest(invalid=invalid):
                await self.request("POST", "/api/plan/items", {
                    "name": "Invalid", "month": self.month, "amount": "10",
                    "direction": "DBIT", "currency": "EUR", **invalid,
                }, status=422)
        item = await self.item()
        for invalid in ({"amount": None}, {"month": "2098-07"}):
            with self.subTest(invalid=invalid):
                await self.request("PATCH", f'/api/plan/items/{item["id"]}', invalid, status=422)
        await self.request("GET", "/api/plan?month=2098-13", status=400)
        self.assertEqual(len((await self.plan())["items"]), 1)

    async def test_links_rechecked_after_exclusion_untracking_move_and_delete(self):
        food = await self.category()
        transaction_id = await self.transaction("30", food)
        item = await self.item(transaction_ids=[transaction_id])
        await self.db.execute("UPDATE transactions SET excluded_from_statistics=true WHERE id=$1", transaction_id)
        plan = await self.plan()
        self.assertEqual((plan["items"][0]["actual"], plan["items"][0]["remaining"]), ("0.00", "50.00"))
        self.assertEqual(plan["totals"][0]["balance"], "970.00")
        await self.db.execute("UPDATE transactions SET excluded_from_statistics=false WHERE id=$1", transaction_id)
        await self.db.execute("UPDATE accounts SET monitored=false WHERE id=$1", self.account_id)
        self.assertEqual((await self.plan())["items"][0]["actual"], "0.00")
        await self.db.execute("UPDATE accounts SET monitored=true WHERE id=$1", self.account_id)
        await self.db.execute("UPDATE transactions SET booking_date=$1 WHERE id=$2",
                              datetime(2098, 7, 1, tzinfo=timezone.utc), transaction_id)
        self.assertEqual((await self.plan())["items"][0]["actual"], "0.00")
        await self.db.execute("DELETE FROM transactions WHERE id=$1", transaction_id)
        row = next(row for row in (await self.plan())["items"] if row["id"] == item["id"])
        self.assertEqual(row["transaction_ids"], [])

    async def test_currency_direction_value_date_and_tracked_cash_boundaries(self):
        food = await self.category(budget="100")
        usd = await self.account("USD", "500")
        unknown = await self.account(balance="70")
        await self.db.execute("UPDATE accounts SET currency=NULL WHERE id=$1", unknown)
        await self.account("EUR", "9999", monitored=False)
        await self.transaction("20", food, value_only=True)
        await self.transaction("30", food, account=usd, currency="USD")
        await self.transaction("40", food, direction="CRDT")
        await self.item(amount="50", currency="USD")
        plan = await self.plan()
        row = next(row for row in plan["categories"] if row["id"] == food)
        self.assertEqual(row["actual"], "20.00")
        totals = {row["currency"]: row for row in plan["totals"]}
        self.assertEqual((totals["EUR"]["balance"], totals["EUR"]["expected_expense"]), ("1020.00", "80.00"))
        self.assertEqual((totals["USD"]["balance"], totals["USD"]["expected_expense"]), ("470.00", "50.00"))
        self.assertEqual(totals[None]["balance"], "70.00")

    async def test_planning_month_uses_stored_utc_and_preserves_display_date(self):
        transaction_id = await self.transaction()
        await self.db.execute(
            "UPDATE transactions SET booking_date=$1,raw_data=$2::json WHERE id=$3",
            datetime(2098, 5, 31, 22, 30, tzinfo=timezone.utc),
            '{"booking_date":"2098-06-01T00:30:00+02:00"}', transaction_id)
        rows = await self.request("GET", "/api/transactions")
        row = next(row for row in rows if row["id"] == transaction_id)
        self.assertEqual(row["planning_month"], "2098-05")
        self.assertTrue(row["date"].startswith("2098-06-01"))
        payload = {"name": "Boundary", "month": self.month, "amount": "30",
                   "direction": "DBIT", "currency": "EUR", "transaction_ids": [transaction_id]}
        await self.request("POST", "/api/plan/items", payload, status=400)
        created = await self.request("POST", "/api/plan/items", {**payload, "month": "2098-05"})
        self.assertEqual((created["actual"], created["remaining"]), ("30.00", "0.00"))
