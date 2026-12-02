"""Concurrent requests and restart/upgrade contracts, without app imports."""
import asyncio

import asyncpg

from parity.support import ParityCase


class PersistenceParityTest(ParityCase):
    async def blocker(self, table, mode):
        connection = await asyncpg.connect(self.database_url)
        self.addAsyncCleanup(connection.close)
        await connection.execute('BEGIN')
        await connection.execute(f'LOCK TABLE "{self.schema}".{table} IN {mode} MODE')
        return connection

    async def wait_blocked(self, connection, table, count=1):
        """Observe actual lock waiters; elapsed time alone never opens the barrier."""
        async with asyncio.timeout(10):
            while True:
                rows = await self.db.fetch(
                    "SELECT query FROM pg_stat_activity WHERE datname=current_database() "
                    "AND $1=ANY(pg_blocking_pids(pid)) AND query ILIKE $2",
                    connection.get_server_pid(), f'%{table}%')
                if len(rows) >= count:
                    return
                await asyncio.sleep(.01)

    async def test_forecast_snapshot_does_not_mix_concurrent_split_and_balance_changes(self):
        food = await self.category('Food', '100')
        home = await self.category('Home', '100')
        transaction = await self.transaction('60', food)
        await self.db.execute('INSERT INTO expense_splits(transaction_id,category_id,amount) '
                              'VALUES($1,$2,20),($1,$3,40)', transaction, food, home)
        before = await self.plan()
        lock = await self.blocker('plan_items', 'ACCESS EXCLUSIVE')
        pending = asyncio.create_task(self.plan())
        try:
            await self.wait_blocked(lock, 'plan_items')
            # Both backends have already read categories/transactions. Splits and
            # balances are read in different orders: neither may escape the snapshot.
            async with self.db.transaction():
                await self.db.execute('UPDATE expense_splits SET amount=30 WHERE transaction_id=$1', transaction)
                await self.db.execute('UPDATE accounts SET balance_adjustment=1050 WHERE id=$1', self.account_id)
        finally:
            await lock.execute('ROLLBACK')
        self.assertEqual(await pending, before)
        after = await self.plan()
        self.assertEqual(after['totals'][0]['balance'], '990.00')
        self.assertEqual({r['id']: r['actual'] for r in after['categories']}, {food: '30.00', home: '30.00'})

    async def test_competing_links_have_one_winner_and_no_orphan_item(self):
        transaction = await self.transaction('20')
        lock = await self.blocker('plan_items', 'SHARE')
        payload = {'name': 'Competing', 'amount': '20', 'direction': 'DBIT',
                   'currency': 'EUR', 'month': self.month, 'transaction_ids': [transaction]}
        requests = [asyncio.create_task(self.client.post('/api/plan/items', json=payload)) for _ in range(2)]
        try:
            await self.wait_blocked(lock, 'plan_items', 2)
        finally:
            await lock.execute('ROLLBACK')
        responses = await asyncio.gather(*requests)
        self.assertEqual(sorted(r.status_code for r in responses), [200, 409],
                         [r.text for r in responses])
        self.assertEqual(await self.db.fetchval('SELECT count(*) FROM plan_item_transactions'), 1)
        self.assertEqual(await self.db.fetchval('SELECT count(*) FROM plan_items'), 1)
        items = (await self.plan())['items']
        self.assertEqual(len(items), 1)
        self.assertEqual(items[0]['transaction_ids'], [transaction])
        self.assertEqual(items[0]['actual'], '20.00')

    async def test_competing_month_initialization_copies_categories_once(self):
        await self.category('Legacy monthly', '42')
        lock = await self.blocker('categories', 'SHARE')
        requests = [asyncio.create_task(self.plan('2098-07')) for _ in range(2)]
        try:
            # SHARE permits reading the missing month, but blocks its INSERT.
            # Count indirect waiters too: an implementation may correctly serialize
            # requests with an owner lock before they reach the category table.
            await self.wait_blocked(lock, 'categories')
            async with asyncio.timeout(10):
                while True:
                    waiting = await self.db.fetchval(
                        'WITH RECURSIVE blocked(pid) AS ('
                        'SELECT $1::integer UNION '
                        'SELECT a.pid FROM pg_stat_activity a JOIN blocked b '
                        'ON b.pid=ANY(pg_blocking_pids(a.pid)) '
                        'WHERE a.datname=current_database()) '
                        'SELECT count(*) FROM blocked WHERE pid<>$1',
                        lock.get_server_pid())
                    if waiting >= len(requests):
                        break
                    await asyncio.sleep(.01)
        finally:
            await lock.execute('ROLLBACK')
        results = await asyncio.gather(*requests)
        self.assertTrue(all(result == results[0] for result in results))
        self.assertEqual(len(results[0]['categories']), 1)
        self.assertEqual(await self.db.fetchval("SELECT count(*) FROM categories WHERE month='2098-07'"), 1)

    async def test_missing_legacy_columns_upgrade_preserves_money_splits_and_links(self):
        food = await self.category('Existing food', '42')
        home = await self.category('Existing home', '80')
        split_transaction = await self.transaction('60', food)
        linked_transaction = await self.transaction('15')
        await self.db.execute('INSERT INTO expense_splits(transaction_id,category_id,amount) '
                              'VALUES($1,$2,20),($1,$3,40)', split_transaction, food, home)
        await self.item('Existing link', '25', transaction_ids=[linked_transaction])
        before_plan = await self.plan()
        before_accounts = await self.request('GET', '/api/accounts')
        before_splits = await self.db.fetch('SELECT * FROM expense_splits ORDER BY id')
        before_links = await self.db.fetch('SELECT * FROM plan_item_transactions ORDER BY item_id,transaction_id')
        await self.stop_backend()
        # Model the absent columns from the legacy migration tests. Rename rather
        # than drop: retain every fixture value for inspection, even on failure.
        # This tests incremental column upgrades, not every historical schema.
        columns = ('currency', 'forecast_mode', 'payment_status', 'budget_period', 'name_customized')
        for column in columns:
            await self.db.execute(f'ALTER TABLE categories RENAME COLUMN {column} TO fixture_previous_{column}')
        for _ in range(2):
            await self.start_backend()
            self.assertEqual(await self.request('GET', '/api/accounts'), before_accounts)
            self.assertEqual(await self.plan(), before_plan)
            self.assertEqual(await self.db.fetch('SELECT * FROM expense_splits ORDER BY id'), before_splits)
            self.assertEqual(await self.db.fetch('SELECT * FROM plan_item_transactions ORDER BY item_id,transaction_id'), before_links)
            defaults = await self.db.fetch('SELECT currency,forecast_mode,payment_status,budget_period,name_customized '
                                           'FROM categories WHERE month=$1 ORDER BY id', self.month)
            self.assertEqual([tuple(row) for row in defaults], [('EUR', 'budget', 'auto', 'month', False)] * 2)
            await self.stop_backend()
