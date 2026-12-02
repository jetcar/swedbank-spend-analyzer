import type { ViewDependencies, Transaction, SplitRow, ExpenseSplitAssignment } from './api-types.js';
import { t as tr, formatMoney as money } from './i18n.js';
import { calculateSplitTotal, escapeHtml, isValidSplit, rebalanceSplitRows } from './expense-domain.js';
import { $, runAction, setStatus, transactionTitle, transactionDescription, bindDialogDismiss } from './dashboard-ui.js';
import { bindCategoryPicker, categoryPickerHtml } from './category-picker.js';
import { cents, decimal } from './finance-domain.js';

export function createSplitEditor({ state, fetchJson, reload }: ViewDependencies) {
  let splitExpense: Transaction | null | undefined = null;
  let splitRows: SplitRow[] = [];

  function renderSplitRows() {
    const available = state.categories.filter(category => category.enabled || splitRows.some(row => row.category_id === category.id));
    document.querySelector<HTMLElement>('#split-rows')!.innerHTML = splitRows.map((row, index) => `
      <div class="split-row">
        ${categoryPickerHtml(available, row.category_id, { label: `${tr('Категории')} ${index+1}` })}
        <input type="number" aria-label="${tr('Сумма')} ${index+1}" min="0.01" step="0.01" data-split-amount="${index}" value="${escapeHtml(row.amount)}">
        ${splitRows.length > 2 ? `<button class="icon-button" aria-label="${tr('Удалить часть')}" data-split-remove="${index}">✕</button>` : ''}
      </div>`).join('');
    document.querySelectorAll<HTMLElement>('#split-rows .category-picker').forEach((picker, index) => bindCategoryPicker(picker, value => { splitRows[index].category_id = Number(value); renderSplitTotal(); }));
    document.querySelectorAll<HTMLInputElement>('[data-split-amount]').forEach(input => input.oninput = () => {
      const changedIndex = Number(input.dataset.splitAmount);
      const result = rebalanceSplitRows(splitRows, changedIndex, input.value, splitExpense?.amount_exact ?? splitExpense?.amount);
      splitRows = result.rows;
      if (result.balancedIndex !== null) {
        const balancedInput = document.querySelector<HTMLInputElement>(`[data-split-amount="${result.balancedIndex}"]`)!;
        if (balancedInput) balancedInput.value = splitRows[result.balancedIndex].amount;
      }
      renderSplitTotal();
    });
    document.querySelectorAll<HTMLElement>('[data-split-remove]').forEach(button => button.onclick = () => { splitRows.splice(Number(button.dataset.splitRemove), 1); renderSplitRows(); renderSplitTotal(); });
    renderSplitTotal();
  }

  function renderSplitTotal() {
    const total = calculateSplitTotal(splitRows);
    const expected = splitExpense?.amount_exact ?? splitExpense?.amount ?? '0.00';
    const unique = new Set(splitRows.map(row => row.category_id)).size === splitRows.length;
    const matches = isValidSplit(splitRows, expected) && unique;
    document.querySelector<HTMLButtonElement>('#split-save')!.disabled = !matches;
    document.querySelector<HTMLElement>('#split-total')!.textContent = `${tr('Распределено: {total} из {expected}', { total: money(total, splitExpense?.currency), expected: money(expected, splitExpense?.currency) })}${matches ? '' : ` · ${unique ? tr('сумма не совпадает') : tr('Выберите разные категории')}`}`;
    document.querySelector<HTMLElement>('#split-total')!.className = `expense-meta ${matches ? '' : 'debit'}`;
  }

  function openSplitModal(expenseId: number) {
    splitExpense = state.transactions.find(expense => expense.id === expenseId);
    if (!splitExpense) return;
    if (state.categories.filter(category => category.enabled).length < 2) { setStatus(() => tr('Для разделения нужны две активные категории')); return; }
    const available = state.categories.filter(category => category.enabled);
    const existing = splitExpense.splits || [];
    const total = cents(splitExpense.amount_exact ?? splitExpense.amount);
    const half = (total + 1n) / 2n;
    splitRows = existing.length >= 2 ? existing.map(row => ({ category_id: row.category_id, amount: row.amount })) : [
      { category_id: available[0]?.id, amount: decimal(half) },
      { category_id: available[1]?.id || available[0]?.id, amount: decimal(total - half) },
    ];
    const description = transactionDescription(splitExpense);
    document.querySelector<HTMLElement>('#split-expense-label')!.textContent = `${transactionTitle(splitExpense)}${description ? ` · ${description}` : ''} · ${money(splitExpense.amount, splitExpense.currency)}`;
    renderSplitRows();
    document.querySelector<HTMLDialogElement>('#transaction-dialog')!.close();
    document.querySelector<HTMLDialogElement>('#split-modal')!.showModal();
  }

  function closeSplitModal() { document.querySelector<HTMLDialogElement>('#split-modal')!.close(); splitExpense = null; }

  async function saveSplit() {
    if (!splitExpense) return;
    const total = calculateSplitTotal(splitRows);
    if (!isValidSplit(splitRows, splitExpense.amount_exact ?? splitExpense.amount) || new Set(splitRows.map(row => row.category_id)).size !== splitRows.length) {
      document.querySelector<HTMLElement>('#split-total')!.textContent = `${tr('Распределено: {total} из {expected}', { total: money(total), expected: money(splitExpense.amount, splitExpense.currency) })} · ${tr('сумма не совпадает')}`;
      document.querySelector<HTMLElement>('#split-total')!.className = 'expense-meta debit';
      return;
    }
    await fetchJson(`/api/expenses/${splitExpense.id}/splits`, { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ splits: splitRows.map(row => ({ category_id: row.category_id, amount: decimal(cents(row.amount)) })) } satisfies ExpenseSplitAssignment) });
    closeSplitModal(); await reload();
  }

  function bind() {
    bindDialogDismiss($<HTMLDialogElement>('#split-modal'));
    $<HTMLButtonElement>('#split-close').onclick = closeSplitModal; $<HTMLButtonElement>('#split-cancel').onclick = closeSplitModal;
    $<HTMLDialogElement>('#split-modal').addEventListener('close', () => { splitExpense = null; });
    $<HTMLButtonElement>('#split-add').onclick = () => {
      const available = state.categories.filter(row => row.enabled);
      splitRows.push({ category_id: available.find(row => !splitRows.some(part => part.category_id === row.id))?.id || available[0]?.id, amount: '0.00' });
      renderSplitRows();
    };
    $<HTMLButtonElement>('#split-save').onclick = event => runAction(event.currentTarget, saveSplit);
  }
  return { bind, open: openSplitModal };
}
