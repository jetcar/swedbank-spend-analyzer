import type { Amount, Category, Transaction, SplitRow } from './api-types.js';
import { cents, decimal } from './finance-domain.js';
export const formatMoney = (amount: Amount, currency = 'EUR') => amount == null ? '—' : `${Number(amount).toFixed(2)} ${currency}`;

export const formatDate = (value: string | null | undefined) => value ? new Date(value).toLocaleDateString('ru-RU') : '—';

export const transactionDateLabel = (kind: Transaction['date_kind'] | undefined) => kind ? ({
  booking: 'Дата бронирования',
  transaction: 'Дата операции',
  value: 'Дата валютирования',
})[kind] : 'Дата недоступна';

export const buildMonthQuery = (endpoint: string, month: string) => `${endpoint}${endpoint.includes('?') ? '&' : '?'}month=${encodeURIComponent(month)}`;

export const buildCategoryQuery = (endpoint: string, month: string, language: string) => `${buildMonthQuery(endpoint, month)}&language=${encodeURIComponent(language)}`;

export function escapeHtml(value: string | number | boolean | null | undefined) {
  return String(value ?? '').replace(/[&<>"']/g, character => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[character] ?? character);
}

export function categoryBudgetState(category: Category) {
  const cents = (value: Amount) => {
    const normalized = String(value ?? 0).trim();
    const match = normalized.match(/^(-?)(\d+)(?:\.(\d+))?$/);
    if (!match) return 0n;
    const fraction = `${match[3] || ''}00`.slice(0, 2);
    return BigInt(`${match[1]}${match[2]}${fraction}`);
  };
  const spent = cents(category.spent);
  const budget = cents(category.available_budget ?? category.monthly_budget ?? category.budget);
  const monthlyBudget = cents(category.monthly_budget ?? category.budget);
  const income = monthlyBudget < 0n;
  const actual = income ? cents(category.earned) : spent;
  const target = budget < 0n ? -budget : budget;
  const limited = target > 0n || ['day', 'week'].includes(category.budget_period);
  const recurring = ['day', 'week'].includes(category.budget_period);
  const overrun = recurring && !income && spent > target ? spent - target : 0n;
  const projectedBudget = (monthlyBudget < 0n ? -monthlyBudget : monthlyBudget) + overrun;
  const percent = target > 0n ? Number((actual * 1000n + target / 2n) / target) / 10 : null;
  const amount = (value: bigint) => {
    const sign = value < 0n ? '-' : '';
    const absolute = value < 0n ? -value : value;
    return `${sign}${absolute / 100n}.${String(absolute % 100n).padStart(2, '0')}`;
  };
  return {
    spent: amount(spent),
    budget: amount(budget),
    projectedBudget: amount(projectedBudget),
    remaining: limited ? amount(target - actual) : null,
    percent,
    status: income ? (actual >= target ? 'income-reached' : 'income-pending')
      : budget === 0n ? (limited ? (spent > 0n ? 'over' : 'within') : 'unlimited')
        : spent > budget ? 'over' : spent === budget ? 'reached' : spent * 10n >= budget * 8n ? 'near' : 'within',
  };
}

export const categoryIcons = ['🍽️', '🚗', '🏠', '📱', '🧾', '🛒', '☕', '🍔', '🥦', '🚌', '⛽', '✈️', '🏥', '💊', '✚', '🎓', '💡', '🔧', '🧱', '🧹', '🎁', '🎮', '🎬', '🎵', '🐾', '👕', '💻', '📚', '💰', '🏦', '🌿', '🏋️'];

export function buildCategoryTabs(categories: Category[], selectedCategory: number | null) {
  return [
    { id: null, name: 'Общий список', icon: '📋' },
    ...categories.filter(category => category.enabled).map(category => ({
      id: category.id,
      name: category.name,
      icon: category.icon,
      active: category.id === selectedCategory,
    })),
  ];
}

export function filterAndSortExpenses(expenses: Transaction[], selectedCategory: number | null, filter = '') {
  const normalizedFilter = filter.toLocaleLowerCase();
  return expenses
    .filter(expense => expense.category_id === selectedCategory && [expense.counterparty_name, expense.description]
      .filter(Boolean).join(' ').toLocaleLowerCase().includes(normalizedFilter))
    .sort((left, right) => {
      if (!left.date && right.date) return -1;
      if (left.date && !right.date) return 1;
      return (right.date || '').localeCompare(left.date || '');
    });
}

export function calculateSplitTotal(rows: SplitRow[]) {
  return decimal(rows.reduce((sum, row) => sum + cents(row.amount), 0n));
}

export function rebalanceSplitRows(rows: SplitRow[], changedIndex: number, amount: Amount, expectedAmount: Amount) {
  const updated = rows.map(row => ({ ...row }));
  if (!updated[changedIndex]) return { rows: updated, balancedIndex: null };
  updated[changedIndex].amount = String(amount ?? '');
  if (updated.length < 2) return { rows: updated, balancedIndex: null };
  const balancedIndex = (changedIndex + 1) % updated.length;
  const fixedCents = updated.reduce((sum, row, index) => index === balancedIndex ? sum : sum + cents(row.amount), 0n);
  const remaining = cents(expectedAmount) - fixedCents;
  updated[balancedIndex].amount = decimal(remaining > 0n ? remaining : 0n);
  return { rows: updated, balancedIndex };
}

export function isValidSplit(rows: SplitRow[], expectedAmount: Amount) {
  return rows.length >= 2 && rows.every(row => /^\d+(?:\.\d{1,2})?$/.test(row.amount) && cents(row.amount) > 0n)
    && cents(calculateSplitTotal(rows)) === cents(expectedAmount);
}

interface DailyPart { id: number; amount: number; category_id: number | null; split?: boolean; date?: string | null; description?: string | null }
interface ExpenseDay { categories: { id: number | null; transactions: DailyPart[] }[] }
export function buildDailyExpenseIndex(days: ExpenseDay[]) {
  const partsById: Record<string, DailyPart[]> = {};
  const expensesById: Record<string, DailyPart> = {};
  for (const day of days) {
    for (const category of day.categories || []) {
      for (const transaction of category.transactions || []) {
        const part = { ...transaction, category_id: category.id };
        partsById[transaction.id] = [...(partsById[transaction.id] || []), part];
      }
    }
  }
  for (const [id, parts] of Object.entries(partsById)) {
    expensesById[id] = {
      ...parts[0],
      amount: parts.reduce((sum, part) => sum + Number(part.amount || 0), 0),
      category_id: parts.length > 1 ? null : parts[0].category_id,
    };
  }
  return { partsById, expensesById };
}

export function getMovePlan({ parts, expense, sourceCategoryId }: { parts?: { category_id: number | null; amount: number; split?: boolean }[]; expense?: { amount: number }; sourceCategoryId?: string | number | null }) {
  const normalizedParts = parts?.length ? parts : [{
    category_id: sourceCategoryId == null || sourceCategoryId === '' ? null : Number(sourceCategoryId),
    amount: Number(expense?.amount || 0),
    split: false,
  }];
  const isSplit = normalizedParts.length > 1 || normalizedParts.some(part => part.split);
  const partsToMove = isSplit ? normalizedParts : [normalizedParts[0]];
  return {
    isSplit,
    partsToMove,
    movedAmount: partsToMove.reduce((sum, part) => sum + Number(part.amount || 0), 0),
  };
}

export function decrementCategoryTotals({ count, total, removedCount, removedAmount }: { count: number; total: number; removedCount: number; removedAmount: number }) {
  return {
    count: Math.max(0, Number(count || 0) - removedCount),
    total: Math.max(0, Number(total || 0) - Number(removedAmount || 0)),
  };
}

export async function refreshCategoryViews({
  loadCategories,
  loadExpenses,
  loadDays,
  renderCategoryManager,
  renderCategories,
  renderExpenses,
}: { loadCategories: () => Promise<unknown>; loadExpenses: () => Promise<unknown>; loadDays: () => Promise<unknown>; renderCategoryManager: () => void; renderCategories: () => void; renderExpenses: () => void }) {
  await Promise.all([loadCategories(), loadExpenses(), loadDays()]);
  renderCategoryManager();
  renderCategories();
  renderExpenses();
}
