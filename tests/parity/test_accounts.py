from parity.support import ParityCase


class AccountsParityTest(ParityCase):
    async def test_balance_currency_name_and_statistics(self):
        transaction = await self.transaction('30.05')
        await self.transaction('50.10', direction='CRDT')
        await self.transaction('99', currency='USD')
        accounts = await self.request('GET', '/api/accounts')
        self.assertEqual(accounts[0]['balance'], '1020.05')
        await self.request('PATCH', f'/api/transactions/{transaction}/statistics', {'excluded_from_statistics': True})
        self.assertEqual((await self.request('GET', '/api/accounts'))[0]['balance'], '1020.05')
        await self.request('PATCH', f'/api/accounts/{self.account_id}/balance', {'balance': '250.01'})
        await self.request('PATCH', f'/api/accounts/{self.account_id}/name', {'name': ' Daily '})
        row = (await self.request('GET', '/api/accounts'))[0]
        self.assertEqual(row['balance'], '250.01')
        self.assertEqual(row['custom_name'], 'Daily')
        self.assertEqual(row['bank_name'], 'Synthetic account')
