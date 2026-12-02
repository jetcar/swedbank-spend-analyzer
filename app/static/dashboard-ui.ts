import { t as tr, getLocale, formatDate as date } from './i18n.js';
import { escapeHtml, transactionDateLabel } from './expense-domain.js';
import { icon } from './icons.js';
import type { Account, Transaction } from './api-types.js';

export const $ = <T extends Element = HTMLElement>(selector: string): T => {
  const element = document.querySelector<T>(selector);
  if (!element) throw new Error(`Missing element: ${selector}`);
  return element;
};
export function formField(form: HTMLFormElement, name: string): HTMLInputElement | HTMLSelectElement {
  const element = form.elements.namedItem(name);
  if (!(element instanceof HTMLInputElement || element instanceof HTMLSelectElement)) throw new Error(`Missing form field: ${name}`);
  return element;
}
export function eventElement(event: Event): Element {
  if (!(event.target instanceof Element)) throw new Error('Expected element event target');
  return event.target;
}
export function eventControl(event: Event): HTMLInputElement | HTMLSelectElement {
  if (!(event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement)) throw new Error('Expected input event target');
  return event.target;
}
export function eventForm(event: Event): HTMLFormElement {
  if (!(event.target instanceof HTMLFormElement)) throw new Error('Expected form event target');
  return event.target;
}
export const empty = (message: string) => `<div class="empty-state">${icon('wallet')}<br>${escapeHtml(message)}</div>`;
export const maskAccount = (account: Account) => account.iban ? `•••• ${account.iban.slice(-4)}` : account.currency || '';

export function setStatus(render: () => string) {
  document.querySelector<HTMLElement>('#status')!.textContent = render();
}

export function renderTransactionDate(transaction: Transaction) {
  return `${escapeHtml(date(transaction?.date))} · ${escapeHtml(tr(transactionDateLabel(transaction?.date_kind)))}`;
}

export function addClientLog(level: string, message: string, details = '') {
  const log = document.querySelector<HTMLElement>('#client-logs')!;
  if (!log) return;
  const time = new Date().toLocaleTimeString(getLocale());
  const suffix = details ? ` — ${details}` : '';
  const line = `[${time}] ${level}: ${message}${suffix}`;
  log.textContent = log.textContent === tr('Ожидание загрузки…') ? line : `${log.textContent}\n${line}`;
  log.textContent = log.textContent.split('\n').slice(-100).join('\n');
  log.scrollTop = log.scrollHeight;
}

export function handleLoadError(error: unknown) {
  const dialog = document.querySelector<HTMLElement>('dialog[open]')!;
  if (dialog) { let alert = dialog.querySelector<HTMLElement>('[data-error]'); if (!alert) { alert = document.createElement('p'); alert.dataset.error = ''; alert.setAttribute('role','alert'); alert.className = 'debit'; dialog.append(alert); } alert.textContent = tr('Не удалось сохранить изменения. Попробуйте ещё раз.'); }
  setStatus(() => tr('Не удалось загрузить данные'));
  addClientLog(tr('ОШИБКА'),tr('Загрузка данных остановлена'),error instanceof Error ? error.message : String(error));
}

export async function runAction(target: EventTarget | null, action: () => unknown, event?: Event) {
  const button = target instanceof HTMLButtonElement || target instanceof HTMLInputElement || target instanceof HTMLSelectElement ? target : null;
  event?.preventDefault();
  document.querySelectorAll<HTMLElement>('[data-error]').forEach(alert => alert.remove());
  if (button) button.disabled = true;
  try { await action(); } catch (error) { handleLoadError(error); } finally { if (button?.isConnected) button.disabled = false; }
}

export function transactionTitle(transaction: Transaction) {
  return transaction.counterparty_name || transaction.description || tr('Без описания');
}

export function transactionDescription(transaction: Transaction) {
  return transaction.counterparty_name && transaction.description ? transaction.description : '';
}

export function bindDialogDismiss(dialog: HTMLDialogElement) {
  const isOutside = (event: MouseEvent) => {
    const bounds = dialog.getBoundingClientRect();
    return event.target === dialog && (event.clientX < bounds.left || event.clientX > bounds.right || event.clientY < bounds.top || event.clientY > bounds.bottom);
  };
  let startedOutside = false;
  dialog.addEventListener('pointerdown', event => { startedOutside = isOutside(event); });
  dialog.addEventListener('click', event => {
    if (startedOutside && isOutside(event)) dialog.close();
    startedOutside = false;
  });
  dialog.addEventListener('close', () => { startedOutside = false; });
}

export function renderSyncStatus(lastSuccessAt: string | null) {
  const time = $<HTMLTimeElement>('#last-sync-time');
  if (lastSuccessAt) {
    time.dateTime = lastSuccessAt;
    time.textContent = new Intl.DateTimeFormat(getLocale(), { dateStyle: 'short', timeStyle: 'short' }).format(new Date(lastSuccessAt));
  } else {
    time.removeAttribute('datetime');
    time.textContent = tr('Ещё не выполнялась');
  }
}
