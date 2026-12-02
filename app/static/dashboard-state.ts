import { buildCategoryQuery } from './expense-domain.js';
import { loadMonthTransactions, loadRecentTransactions } from './finance-domain.js';
import { accountSchema, categorySchema, planSchema, syncStatusSchema, type DashboardState, type ViewDependencies } from './api-types.js';

export function createDashboardState(today = new Date()): DashboardState {
  return {
    accounts: [], categories: [], transactions: [], chartTransactions: [], plan: null, syncStatus: { last_success_at: null },
    selectedMonth: `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}`,
  };
}

export function createDashboardLoader({ state, fetchJson, getLanguage, onLoaded }: Omit<ViewDependencies, 'reload'> & { getLanguage: () => string; onLoaded: () => void }) {
  let version = 0;
  return async function load() {
    const requestedVersion = ++version;
    const month = state.selectedMonth;
    const language = getLanguage();
    let result;
    try {
      // Category loading initializes a new month; let it finish before the plan
      // reads the same month so concurrent requests cannot copy it twice.
      const categories = fetchJson(buildCategoryQuery('/api/categories', month, language)).then(value => categorySchema.array().parse(value));
      result = await Promise.all([
        fetchJson('/api/accounts').then(value => accountSchema.array().parse(value)),
        categories,
        loadMonthTransactions(fetchJson, month),
        loadRecentTransactions(fetchJson, 30),
        fetchJson('/api/sync').then(value => syncStatusSchema.parse(value)),
        categories.then(() => fetchJson(buildCategoryQuery('/api/plan', month, language))).then(value => planSchema.parse(value)),
      ]);
    } catch (error) {
      if (requestedVersion !== version) return false;
      throw error;
    }
    if (requestedVersion !== version) return false;
    [state.accounts, state.categories, state.transactions, state.chartTransactions, state.syncStatus, state.plan] = result;
    onLoaded();
    return true;
  };
}
