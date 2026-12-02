import { categoryUpdateSchema, budgetPeriodSchema, type ViewDependencies, type CategorySettings, type NewCategory } from './api-types.js';
import { t as tr } from './i18n.js';
import { categoryIcons, escapeHtml } from './expense-domain.js';
import { icon } from './icons.js';
import { $, runAction, formField, eventForm, eventControl, eventElement } from './dashboard-ui.js';
import { renderBudgetStatus } from './budget-status.js';

const periodOptions = (period: string) => [
  ['month', 'За месяц'], ['week', 'За неделю'], ['day', 'За день'],
].map(([value, label]) => `<option value="${value}" ${period === value ? 'selected' : ''}>${tr(label)}</option>`).join('');

export function createCategoriesView({ state, fetchJson, reload }: ViewDependencies) {
  function openIconPicker(input: HTMLInputElement) {
    const picker = document.querySelector<HTMLElement>('#icon-picker')!;
    picker.innerHTML = categoryIcons.map(icon => `<button type="button" class="${icon === '✚' ? 'medical-cross' : ''}" data-picker-icon="${icon}">${icon}</button>`).join('');
    const rect = input.getBoundingClientRect();
    picker.style.left = `${Math.max(8, Math.min(rect.left, window.innerWidth - 280))}px`;
    picker.style.top = `${Math.min(rect.bottom + 6, window.innerHeight - 260)}px`;
    picker.hidden = false;
    picker.querySelectorAll<HTMLButtonElement>('[data-picker-icon]').forEach(button => button.onclick = () => {
      input.value = button.dataset.pickerIcon ?? '';
      input.dispatchEvent(new Event('change', { bubbles: true }));
      picker.hidden = true;
    });
  }

  function renderCategoryManager() {
    document.querySelector<HTMLElement>('#category-manager')!.innerHTML = state.categories.length ? state.categories.map(category => `
      <div class="expense" data-manager-category="${escapeHtml(category.id)}">
        <input class="category-icon-input${category.icon === '✚' ? ' medical-cross' : ''}" value="${escapeHtml(category.icon)}" maxlength="4" readonly title="${tr('Выбрать иконку')}" data-category-icon="${escapeHtml(category.id)}">
        <div class="expense-main"><input class="category-name-input" value="${escapeHtml(category.name)}" maxlength="100" required aria-label="${tr('Название категории')}: ${escapeHtml(category.name)}" title="${tr('Enter — сохранить, Escape — отменить')}" data-category-name="${escapeHtml(category.id)}"><div class="expense-meta">${category.enabled ? tr('Включена') : tr('Выключена')}</div></div>
        <div class="category-metrics">
          <div class="category-metric"><span>${category.budget_period === 'month'
            ? Number(category.monthly_budget) < 0 ? tr('Доходы за месяц') : tr('Расходы за месяц')
            : Number(category.monthly_budget) < 0 ? tr('Доходы к текущей дате') : tr('Расходы к текущей дате')}</span>${renderBudgetStatus(category)}</div>
          <div class="category-metric"><span>${Number(category.budget) < 0 ? tr('Ожидаемый доход') : tr('Бюджет')}</span><input type="number" step="0.01" value="${escapeHtml(category.budget || '')}" placeholder="∞" title="${tr('Отрицательный бюджет — ожидаемый доход')}" data-category-budget="${escapeHtml(category.id)}"><select data-category-budget-period="${escapeHtml(category.id)}" aria-label="${tr('Период бюджета')}: ${escapeHtml(category.name)}">${periodOptions(category.budget_period || 'month')}</select><small class="muted">${tr('За месяц')}: ${escapeHtml(category.monthly_budget)}</small></div>
        </div>
        <div class="category-rules">
          <span>${tr('Автоматическое назначение')}</span>
          <div class="category-rule-list">${(category.auto_keywords || []).map(keyword => `<button type="button" class="category-rule" data-category-rule-remove="${escapeHtml(category.id)}" data-keyword="${escapeHtml(keyword)}" title="${tr('Удалить правило')}"><span>${escapeHtml(keyword)}</span> ×</button>`).join('') || `<small class="muted">${tr('Правил пока нет')}</small>`}</div>
          <form class="category-rule-form" data-category-rule-form="${escapeHtml(category.id)}"><input name="keyword" maxlength="100" required placeholder="${tr('Например, CUBE CAFE')}" aria-label="${tr('Фраза в описании или получателе')}"><button type="submit" class="secondary">${tr('Добавить правило')}</button></form>
        </div>
        <label class="switch"><input type="checkbox" ${category.enabled ? 'checked' : ''} data-category-enabled="${escapeHtml(category.id)}"> ${tr('Вкл.')}</label>
        <button class="icon-button" title="${tr('Удалить категорию')}" data-category-delete="${escapeHtml(category.id)}">${icon('trash')}</button>
      </div>`).join('') : `<div class="muted">${tr('В этом месяце категорий нет')}</div>`;
    function saveSetting(input: EventTarget | null, id: number, settings: CategorySettings) {
      return runAction(input, async () => {
        try { await updateCategory(id, settings); }
        catch (error) {
          renderCategoryManager(); improveControls();
          if (settings.name !== undefined) {
            const alert = document.createElement('p');
            alert.setAttribute('role', 'alert');
            alert.dataset.error = '';
            alert.className = 'debit expense-meta';
            alert.textContent = tr('Не удалось переименовать категорию. Проверьте, что имя не занято, и попробуйте ещё раз.');
            document.querySelector<HTMLElement>(`[data-manager-category="${id}"] .expense-main`)?.append(alert);
          }
          throw error;
        }
        await reload();
      });
    }
    document.querySelectorAll<HTMLInputElement>('[data-category-name]').forEach(input => {
      const id = Number(input.dataset.categoryName);
      const category = state.categories.find(row => row.id === id)!;
      input.oninput = () => input.setCustomValidity('');
      input.onchange = () => {
        const name = input.value.trim();
        input.value = name;
        input.setCustomValidity(name ? '' : tr('Введите название категории'));
        if (!input.reportValidity() || name === category.name) return;
        return saveSetting(input, id, { name });
      };
      input.onkeydown = event => {
        if (event.key === 'Escape') {
          input.value = category.name;
          input.setCustomValidity('');
        }
        if (event.key === 'Enter' || event.key === 'Escape') {
          event.preventDefault();
          input.blur();
        }
      };
    });
    document.querySelectorAll<HTMLInputElement>('[data-category-budget]').forEach(input => input.onchange = () => saveSetting(input, Number(input.dataset.categoryBudget), { budget: input.value || '0' }));
    document.querySelectorAll<HTMLSelectElement>('[data-category-budget-period]').forEach(input => input.onchange = () => saveSetting(input, Number(input.dataset.categoryBudgetPeriod), { budget_period: budgetPeriodSchema.parse(input.value) }));
    document.querySelectorAll<HTMLInputElement>('[data-category-enabled]').forEach(input => input.onchange = () => saveSetting(input, Number(input.dataset.categoryEnabled), { enabled: input.checked }));
    document.querySelectorAll<HTMLInputElement>('[data-category-icon]').forEach(input => input.onchange = () => {
      if (input.value.trim()) saveSetting(input, Number(input.dataset.categoryIcon), { icon: input.value.trim() });
    });
    document.querySelectorAll<HTMLInputElement>('[data-category-icon]').forEach(input => input.onclick = () => openIconPicker(input));
    document.querySelectorAll<HTMLFormElement>('[data-category-rule-form]').forEach(form => form.onsubmit = event => {
      event.preventDefault();
      const id = Number(form.dataset.categoryRuleForm);
      const category = state.categories.find(row => row.id === id)!;
      const keyword = formField(form, 'keyword').value.trim();
      if (!keyword) return;
      const keywords = [...(category.auto_keywords || []), keyword];
      return saveSetting(event.submitter, id, { auto_keywords: keywords });
    });
    document.querySelectorAll<HTMLElement>('[data-category-rule-remove]').forEach(button => button.onclick = () => {
      const id = Number(button.dataset.categoryRuleRemove);
      const category = state.categories.find(row => row.id === id)!;
      const keywords = (category.auto_keywords || []).filter(keyword => keyword !== button.dataset.keyword);
      return saveSetting(button, id, { auto_keywords: keywords });
    });
    const newCategoryIcon = document.querySelector<HTMLInputElement>('#category-form input[name="icon"]')!;
    if (newCategoryIcon) newCategoryIcon.onclick = () => openIconPicker(newCategoryIcon);
    document.querySelectorAll<HTMLElement>('[data-category-delete]').forEach(button => button.onclick = () => {
      if (!confirm(tr('Удалить категорию за этот месяц? Операции станут без категории.'))) return;
      return runAction(button, async () => {
        await fetchJson(`/api/categories/${button.dataset.categoryDelete}`, { method: 'DELETE' });
        await reload();
      });
    });
  }

  async function updateCategory(id: number, settings: CategorySettings) {
    const updated = categoryUpdateSchema.parse(await fetchJson(`/api/categories/${id}`, { method: 'PATCH', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(settings) }));
    const category = state.categories.find(row => row.id === id)!;
    if (category) Object.assign(category, settings, updated);
  }

  function improveControls() {
    document.querySelectorAll<HTMLInputElement>('[data-category-budget]').forEach(input => input.setAttribute('aria-label',`${tr('Бюджет')}: ${state.categories.find(row => row.id === Number(input.dataset.categoryBudget))?.name}`));
    document.querySelectorAll<HTMLInputElement>('[data-category-icon]').forEach(input => { input.setAttribute('aria-label',tr('Выбрать иконку')); input.onkeydown = event => { if (event.key === 'Enter' || event.key === ' ') {event.preventDefault();openIconPicker(input);} }; });
    document.querySelectorAll<HTMLInputElement>('[data-category-enabled]').forEach(input => input.setAttribute('aria-label',`${tr('Включена')}: ${state.categories.find(row => row.id === Number(input.dataset.categoryEnabled))?.name}`));
  }

  function bind() {
    $<HTMLFormElement>('#category-form').onsubmit = event => runAction(event.submitter, async () => {
      const form = eventForm(event);
      await fetchJson('/api/categories', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name: formField(form, 'name').value, icon: formField(form, 'icon').value, month: state.selectedMonth, budget: formField(form, 'budget').value || '0', budget_period: budgetPeriodSchema.parse(formField(form, 'budget_period').value) } satisfies NewCategory) });
      form.reset(); await reload();
    }, event);
    $('#category-form input[name="icon"]').onkeydown = event => {
      if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); openIconPicker(eventControl(event) as HTMLInputElement); }
    };
    document.addEventListener('click', event => { if (!eventElement(event).closest('#icon-picker') && !eventElement(event).closest('.category-icon-input')) $('#icon-picker').hidden = true; });
    document.addEventListener('keydown', event => { if (event.key === 'Escape') $('#icon-picker').hidden = true; });
  }
  return { bind, render() { renderCategoryManager(); improveControls(); $('#category-count').textContent = String(state.categories.length); } };
}
