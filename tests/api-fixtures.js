// Complete synthetic wire DTOs. Keep invalid-data tests separate from these builders.
export function accountDto(row = {}) {
  return { id: 1, iban: null, name: null, bank_name: null, custom_name: null,
    currency: 'EUR', monitored: true, balance: '0.00', ...row };
}
export function categoryDto(row = {}) {
  const result = { id: 1, name: 'Food', icon: '🍽️', month: '2026-11', budget: '0.00',
    budget_period: 'month', monthly_budget: '0.00', available_budget: row.monthly_budget ?? '0.00',
    enabled: true, spent: '0.00', earned: '0.00', currency: 'EUR', forecast_mode: 'budget',
    payment_status: 'auto', use_previous_month_items: false, auto_keywords: [], ...row };
  for (const key of ['budget','monthly_budget','available_budget','spent','earned']) result[key] = String(result[key]);
  return result;
}
export function transactionDto(row = {}) {
  const result = { id: 1, account_id: 1, category_id: null, category_details: null, splits: [],
    date: null, date_kind: null, booking_date: null, transaction_date: null, value_date: null,
    planning_month: null, amount: '0.00', amount_exact: '0.00', currency: 'EUR', direction: 'DBIT',
    counterparty_name: null, description: null, category: null, excluded_from_statistics: false, ...row };
  if (result.amount !== null) result.amount = String(result.amount);
  result.splits = result.splits.map(part => ({ category: null, ...part, amount: String(part.amount) }));
  return result;
}
export const emptyPlan = () => ({ month: '2026-11', is_current_month: true, totals: [], categories: [], items: [] });
export function emptyResponse(url) {
  if (url.startsWith('/api/plan')) return emptyPlan();
  if (url === '/api/sync') return { last_success_at: null };
  return [];
}
