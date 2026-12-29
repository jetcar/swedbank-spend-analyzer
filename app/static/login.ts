import { getLanguage, setLanguage, translatePage } from './i18n.js';
import './demo-controls.js';

const language = document.querySelector<HTMLSelectElement>('#language')!;
const passiLanguage = document.querySelector<HTMLSelectElement>('#passi-language');
const passiEcoToggle = document.querySelector<HTMLButtonElement>('#passi-eco-toggle');
const passiEcoNav = document.querySelector<HTMLElement>('#passi-eco-nav');
if (passiEcoToggle && passiEcoNav) {
  passiEcoToggle.addEventListener('click', () => {
    const open = passiEcoNav.classList.toggle('open');
    passiEcoToggle.setAttribute('aria-expanded', String(open));
  });
}
const applyLanguage = (next: string) => {
  setLanguage(next);
  language.value = getLanguage();
  if (passiLanguage) passiLanguage.value = getLanguage();
  translatePage();
};

language.value = getLanguage();
if (passiLanguage) {
  passiLanguage.value = getLanguage();
  passiLanguage.addEventListener('change', () => applyLanguage(passiLanguage.value));
}
language.addEventListener('change', () => applyLanguage(language.value));
document.querySelector<HTMLInputElement>('#return-url')!.value = new URLSearchParams(location.search).get('return_url') || '/';
translatePage();
try {
  if (typeof navigator !== 'undefined' && navigator.sendBeacon) {
    const body = JSON.stringify({
      app: 'finance',
      path: location.pathname || '/auth/login',
      referrer: document.referrer || null,
    });
    navigator.sendBeacon('/api/analytics/collect', new Blob([body], { type: 'application/json' }));
  }
} catch {
  /* Ignore telemetry transport errors on login screen. */
}
