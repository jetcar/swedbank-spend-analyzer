import { transactionSchema, type Amount, type Transaction, type FetchJson, type ChartCategory, type ChartDay } from './api-types.js';
// Keep exact decimal amounts through aggregation; currencies are never combined.
export function cents(value: Amount) {
  const match = String(value ?? '0').match(/^(-?)(\d+)(?:\.(\d{1,2}))?$/);
  if (!match) return 0n;
  return (match[1] ? -1n : 1n) * (BigInt(match[2]) * 100n + BigInt((match[3] || '').padEnd(2, '0')));
}
export function decimal(value: bigint) {
  const absolute = value < 0n ? -value : value;
  return `${value < 0n ? '-' : ''}${absolute / 100n}.${String(absolute % 100n).padStart(2, '0')}`;
}
export function currencyTotals<T extends { currency?: string | null; amount_exact?: Amount; amount?: Amount }>(rows: T[], amount: (row: T) => Amount = row => row.amount_exact ?? row.amount) {
  const totals = new Map<string, bigint>();
  for (const row of rows) {
    const currency = row.currency || 'XXX';
    totals.set(currency, (totals.get(currency) || 0n) + cents(amount(row)));
  }
  return [...totals].map(([currency, total]) => ({ currency, amount: decimal(total) }));
}
export function filterTransactions(rows: Transaction[], { search = '', account = '', category = '', direction = '' } = {}) {
  const normalizedSearch = search.toLocaleLowerCase();
  return rows.filter(row => (!search || [row.counterparty_name, row.description]
    .filter(Boolean).join(' ').toLocaleLowerCase().includes(normalizedSearch))
    && (!account || row.account_id === Number(account))
    && (!direction || row.direction === direction)
    && (!category || (category === 'none' ? row.category_id == null && !row.splits?.length
      : row.category_id === Number(category) || row.splits?.some(part => part.category_id === Number(category)))));
}
function categoryAllocation(row: Transaction, amount: string): ChartCategory {
  const category = row.category_details;
  return {
    key: category ? `${category.icon || ''}|${category.name}` : 'uncategorized',
    name: category?.name || '',
    icon: category?.icon || '',
    amount,
  };
}
function addCategory(target: Map<string, ChartCategory>, allocation: ChartCategory) {
  const existing = target.get(allocation.key);
  if (existing) existing.amount = decimal(cents(existing.amount) + cents(allocation.amount));
  else target.set(allocation.key, allocation);
}
export function buildCashflowDays(rows: Transaction[], range: string | number, now = new Date()) {
  const length = Math.max(1, Math.min(30, Number(range) || 30));
  const end = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate()));
  const days: ChartDay[] = Array.from({ length }, (_, index) => {
    const value = new Date(end);
    value.setUTCDate(value.getUTCDate() - (length - index - 1));
    return { date: value.toISOString().slice(0, 10), income: '0.00', expense: '0.00', incomeCategories: [], expenseCategories: [] };
  });
  const byDate = new Map(days.map(day => [day.date, day]));
  const categoryTotals = new Map(days.map(day => [day.date, { income: new Map<string, ChartCategory>(), expense: new Map<string, ChartCategory>() }]));
  for (const row of rows) {
    const day = byDate.get(row.date?.slice(0, 10) ?? '');
    if (day && (row.direction === 'CRDT' || row.direction === 'DBIT')) {
      const direction = row.direction === 'CRDT' ? 'income' : 'expense';
      const signed = cents(row.amount_exact ?? row.amount);
      const amount = decimal(signed < 0n ? -signed : signed);
      day[direction] = decimal(cents(day[direction]) + cents(amount));
      const totals = categoryTotals.get(day.date)![direction];
      if (row.splits?.length) {
        for (const split of row.splits) {
          const category = split.category;
          addCategory(totals, {
            key: category ? `${category.icon || ''}|${category.name}` : 'uncategorized',
            name: category?.name || '', icon: category?.icon || '',
            amount: decimal(cents(split.amount) < 0n ? -cents(split.amount) : cents(split.amount)),
          });
        }
      } else addCategory(totals, categoryAllocation(row, amount));
    }
  }
  for (const day of days) {
    const totals = categoryTotals.get(day.date)!;
    const descending = (a: ChartCategory, b: ChartCategory) => cents(a.amount) > cents(b.amount) ? -1 : cents(a.amount) < cents(b.amount) ? 1 : 0;
    day.incomeCategories = [...totals.income.values()].sort(descending);
    day.expenseCategories = [...totals.expense.values()].sort(descending);
  }
  return days;
}
export async function loadMonthTransactions(fetchJson: FetchJson, month: string) {
  return loadTransactionPages(fetchJson, `month=${encodeURIComponent(month)}`);
}
export async function loadRecentTransactions(fetchJson: FetchJson, days = 30) {
  return loadTransactionPages(fetchJson, `days=${encodeURIComponent(days)}`);
}
async function loadTransactionPages(fetchJson: FetchJson, query: string) {
  const rows: Transaction[] = [];
  let before = '';
  for (;;) {
    const page = transactionSchema.array().parse(await fetchJson(`/api/transactions?limit=1000&page_by_id=true&${query}${before}`));
    rows.push(...page);
    if (page.length < 1000) break;
    const lastId = page.at(-1)!.id;
    if (before === `&before_id=${lastId}`) throw new Error('Transaction pagination did not advance');
    before = `&before_id=${lastId}`;
  }
  return rows.sort((a, b) => (b.date || '').localeCompare(a.date || '') || b.id - a.id);
}
