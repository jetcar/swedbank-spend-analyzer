import { authStatusSchema } from './api-types.js';
import { getHeaderLocale, getLanguage, headerAuthLabel, setHeaderLocale, translatePage } from './i18n.js';
import './demo-controls.js';

const signOut = document.getElementById('sign-out')!;
const passiSignOut = document.querySelector<HTMLAnchorElement>('#passi-sign-out');
const passiSignIn = document.querySelector<HTMLAnchorElement>('#passi-sign-in');
const passiAnalyticsLink = document.querySelector<HTMLAnchorElement>('#passi-analytics-link');
const passiUserEmail = document.querySelector<HTMLElement>('#passi-user-email');
const passiEcoToggle = document.querySelector<HTMLButtonElement>('#passi-eco-toggle');
const passiEcoNav = document.querySelector<HTMLElement>('#passi-eco-nav');
const sidebarLanguage = document.querySelector<HTMLSelectElement>('#language');
const passiLanguage = document.querySelector<HTMLSelectElement>('#passi-language');

const syncHeaderAuthLabels = () => {
  const signInLabel = passiSignIn?.querySelector('span');
  if (signInLabel) signInLabel.textContent = headerAuthLabel('login');
  const signOutLabel = passiSignOut?.querySelector('span');
  if (signOutLabel) signOutLabel.textContent = headerAuthLabel('logout');
};

if (passiEcoToggle && passiEcoNav) {
  passiEcoToggle.addEventListener('click', () => {
    const open = passiEcoNav.classList.toggle('open');
    passiEcoToggle.setAttribute('aria-expanded', String(open));
  });
}

if (sidebarLanguage && passiLanguage) {
  passiLanguage.value = getHeaderLocale();
  syncHeaderAuthLabels();
  passiLanguage.addEventListener('change', () => {
    setHeaderLocale(passiLanguage.value);
    sidebarLanguage.value = getLanguage();
    sidebarLanguage.dispatchEvent(new Event('change'));
    syncHeaderAuthLabels();
  });
  sidebarLanguage.addEventListener('change', () => {
    passiLanguage.value = getHeaderLocale();
    syncHeaderAuthLabels();
  });
}

signOut.addEventListener('click', () => { location.assign('/auth/logout'); });
fetch('/auth/status', { cache: 'no-store' })
  .then(async response => response.ok ? authStatusSchema.parse(await response.json()) : null)
  .then(status => {
    const canSignOut = Boolean(status?.enabled && status.authenticated);
    signOut.hidden = !canSignOut;
    if (passiSignOut) passiSignOut.hidden = !canSignOut;
    if (passiSignIn) passiSignIn.hidden = !status?.enabled || Boolean(status.authenticated);
    const demo = status?.demo === true;
    if (passiAnalyticsLink) passiAnalyticsLink.hidden = !(canSignOut && !demo && status?.is_admin === true);
    if (passiUserEmail) {
      const email = canSignOut && !demo ? (status?.email ?? '') : '';
      passiUserEmail.textContent = email;
      passiUserEmail.hidden = !email;
    }
    document.getElementById('demo-entry')!.hidden = demo;
    document.getElementById('demo-notice')!.hidden = !demo;
    document.body.dataset.demo = String(demo);
    if (demo) {
      document.querySelectorAll<HTMLElement>('[data-connect] [data-i18n]').forEach(label => { label.dataset.i18n = 'Подключить sandbox'; });
      translatePage();
    }
  })
  .catch(() => { /* Keep the financial dashboard usable if the status request fails. */ });

const sendFinanceBeacon = (includeRef: boolean) => {
  try {
    if (typeof navigator === 'undefined' || !navigator.sendBeacon) return;
    const hashView = location.hash ? location.hash.replace(/^#/, '/') : '/overview';
    const body = JSON.stringify({
      app: 'finance',
      path: hashView,
      referrer: includeRef ? (document.referrer || null) : null,
    });
    navigator.sendBeacon('/api/analytics/collect', new Blob([body], { type: 'application/json' }));
  } catch {
    /* Never block UI on telemetry errors. */
  }
};
sendFinanceBeacon(true);
window.addEventListener('hashchange', () => sendFinanceBeacon(false));
