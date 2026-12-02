"""Safety gates must fail before any database connection or subprocess."""
from pathlib import Path
import runpy
import unittest
from unittest.mock import AsyncMock, patch


RUNNER = runpy.run_path(str(Path(__file__).resolve().parents[2] / 'scripts/run-backend-parity.py'))


class RunnerSafetyTest(unittest.IsolatedAsyncioTestCase):
    async def test_remote_and_non_postgresql_targets_are_rejected(self):
        for url in ('postgresql://db.example.test/postgres', 'postgresql://192.0.2.1/postgres',
                    'https://localhost/postgres', 'postgresql:///postgres'):
            with self.subTest(url=url), patch('asyncpg.connect', new_callable=AsyncMock) as connect:
                with self.assertRaises(ValueError):
                    await RUNNER['provision'](url)
                connect.assert_not_called()

    async def test_sqlalchemy_connection_overrides_are_rejected(self):
        for suffix in ('?host=db.example.test', '?database=existing', '?dbname=existing', '#fragment'):
            with self.subTest(suffix=suffix), patch('asyncpg.connect', new_callable=AsyncMock) as connect:
                with self.assertRaises(ValueError):
                    await RUNNER['provision']('postgresql://localhost/postgres' + suffix)
                connect.assert_not_called()

    async def test_local_database_is_new_and_existing_database_is_not_cleared(self):
        connection = AsyncMock()
        with patch('asyncpg.connect', new_callable=AsyncMock, return_value=connection):
            url = await RUNNER['provision']('postgresql://localhost/postgres')
        self.assertRegex(url, r'^postgresql://localhost/bank_parity_[0-9a-f]{32}$')
        connection.execute.assert_awaited_once()
        statement = connection.execute.await_args.args[0]
        self.assertRegex(statement, r'^CREATE DATABASE "bank_parity_[0-9a-f]{32}"$')
        connection.close.assert_awaited_once()
