import { expect, test } from 'vitest';
import { accountSchema, categorySchema, transactionSchema, planSchema } from '../app/static/api-types.ts';
import { createDashboardLoader, createDashboardState } from '../app/static/dashboard-state.ts';
import { accountDto, categoryDto, transactionDto, emptyResponse } from './api-fixtures.js';

test('money wire contracts preserve exact decimal strings and reject floating point JSON', () => {
  expect(accountSchema.parse(accountDto({ balance: '9999999999999999.99' })).balance).toBe('9999999999999999.99');
  expect(accountSchema.safeParse(accountDto({ balance: 12.34 })).success).toBe(false);
  expect(transactionSchema.safeParse(transactionDto({ amount_exact: 'NaN' })).success).toBe(false);
  expect(categorySchema.safeParse(categoryDto({ budget: '1.234' })).success).toBe(false);
});

test('DTOs reject missing fields, wrong flags and unknown enum variants', () => {
  expect(accountSchema.safeParse({ id: 1 }).success).toBe(false);
  expect(accountSchema.safeParse(accountDto({ monitored: 'false' })).success).toBe(false);
  expect(transactionSchema.safeParse(transactionDto({ direction: 'TRANSFER' })).success).toBe(false);
  expect(categorySchema.safeParse(categoryDto({ budget_period: 'year' })).success).toBe(false);
  expect(planSchema.safeParse({ totals: [] }).success).toBe(false);
});

test('legacy numeric display amounts normalize without replacing exact money', () => {
  const parsed = transactionSchema.parse(transactionDto({ amount: 12.5, amount_exact: '12.50' }));
  expect(parsed.amount).toBe('12.5');
  expect(parsed.amount_exact).toBe('12.50');
  for (const amount of [true, {}, Infinity, NaN, 1.234, 1e21]) {
    expect(transactionSchema.safeParse(transactionDto({ amount })).success).toBe(false);
  }
  expect(transactionSchema.safeParse(transactionDto({ amount_exact: 12.5 })).success).toBe(false);
});

test('nullable bank fields are explicit and unknown provider data does not enter UI state', () => {
  const parsed = transactionSchema.parse({ ...transactionDto(), description: null, unexpected: { nested: true } });
  expect(parsed.description).toBeNull();
  expect(parsed).not.toHaveProperty('unexpected');
});

test('a malformed API snapshot never replaces the previous valid dashboard', async () => {
  const state = createDashboardState();
  const previous = state.accounts = [accountDto({ balance: '42.00' })];
  const load = createDashboardLoader({ state, getLanguage: () => 'en', onLoaded: () => { throw new Error('must not render invalid data'); },
    fetchJson: async url => url === '/api/accounts' ? [accountDto({ balance: false })] : emptyResponse(url),
  });
  await expect(load()).rejects.toThrow();
  expect(state.accounts).toBe(previous);
  expect(state.accounts[0].balance).toBe('42.00');
});
