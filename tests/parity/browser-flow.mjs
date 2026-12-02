import assert from 'node:assert/strict';
import {chromium} from 'playwright';
import {accountSchema, categorySchema, transactionSchema, planSchema} from '../../app/static/api-types.ts';

const url = process.env.PARITY_BROWSER_URL;
assert.match(url, /^https:\/\/127\.0\.0\.1:\d+$/);
const account = Number(process.env.PARITY_BROWSER_ACCOUNT);
const transaction = Number(process.env.PARITY_BROWSER_TRANSACTION);
const month = process.env.PARITY_BROWSER_MONTH;
const browser = await chromium.launch({headless: true,
  ...(process.env.PLAYWRIGHT_CHANNEL ? {channel: process.env.PLAYWRIGHT_CHANNEL} : {})});
const context = await browser.newContext({ignoreHTTPSErrors: true, timezoneId: 'Europe/Tallinn'});
const page = await context.newPage();
page.setDefaultTimeout(15000);
const errors = [];
page.on('pageerror', error => errors.push(error.message));
page.on('console', message => { if (message.type() === 'error') console.error('Browser console:', message.text()); });
page.on('response', response => { if (response.status() >= 400) console.error('HTTP failure:', response.status(), response.url()); });
async function json(path) {
  const response = await page.request.get(url + path);
  assert.equal(response.status(), 200, await response.text());
  return response.json();
}
async function write(path, method, action) {
  const pending = page.waitForResponse(response => new URL(response.url()).pathname === path && response.request().method() === method);
  await action();
  const response = await pending;
  assert.ok(response.ok(), await response.text());
  return response.json();
}
try {
  assert.equal((await page.request.get(url + '/api/accounts')).status(), 401);
  await page.goto(url);
  await page.locator('form[action="/auth/start"] button[type=submit]').click();
  await page.locator('[data-view="accounts"]').waitFor();
  assert.equal((await json('/auth/status')).authenticated, true);
  accountSchema.array().parse(await json('/api/accounts'));
  categorySchema.array().parse(await json(`/api/categories?month=${month}&language=en`));
  transactionSchema.array().parse(await json(`/api/transactions?month=${month}`));
  planSchema.parse(await json(`/api/plan?month=${month}&language=en`));
  await page.locator('#language').selectOption('en');
  await page.locator('[data-view="accounts"]').click();
  await page.locator(`[data-name-edit="${account}"]`).click();
  await page.locator(`#account-name-${account}`).fill('Daily account');
  const nameRequest = page.waitForRequest(request => new URL(request.url()).pathname === `/api/accounts/${account}/name` && request.method() === 'PATCH');
  const renamed = await write(`/api/accounts/${account}/name`, 'PATCH', () => page.locator(`[data-name-form="${account}"] button[type=submit]`).click());
  assert.deepEqual((await nameRequest).postDataJSON(), {name: 'Daily account'});
  assert.equal(renamed.name, 'Daily account');
  assert.equal((await json('/api/accounts')).find(row => row.id === account).name, 'Daily account');
  await page.locator('[data-view="categories"]').click();
  const form = page.locator('#category-form');
  await form.locator('[name=name]').fill('Work lunch');
  await form.locator('[name=budget]').fill('40');
  await form.locator('[name=budget_period]').selectOption('day');
  const category = await write('/api/categories', 'POST', () => form.locator('button[type=submit]').click());
  const rule = page.locator(`[data-category-rule-form="${category.id}"]`);
  await rule.locator('[name=keyword]').fill('CUBE CAFE');
  await write(`/api/categories/${category.id}`, 'PATCH', () => rule.locator('button[type=submit]').click());
  await page.locator('[data-view="operations"]').click();
  await page.locator('#transaction-search').fill('CUBE CAFE');
  await page.locator(`#transactions [data-transaction="${transaction}"]`).waitFor();
  await page.locator('[data-view="plan"]').click();
  await page.locator('#add-plan-item').click();
  const plan = page.locator('#plan-item-form');
  await plan.locator('[name=name]').fill('Lunch allowance');
  await plan.locator('[name=amount]').fill('45');
  await plan.locator('[name=payment_status]').selectOption('open');
  await plan.locator(`[name=transaction_ids][value="${transaction}"]`).check();
  const item = await write('/api/plan/items', 'POST', () => plan.locator('[type=submit]').click());
  await page.locator('#plan-item-dialog').waitFor({state: 'hidden'});
  await page.reload();
  await page.locator(`[data-edit-plan="${item.id}"]`).click();
  assert.equal(await plan.locator('[name=name]').inputValue(), 'Lunch allowance');
  assert.equal(await plan.locator(`[name=transaction_ids][value="${transaction}"]`).isChecked(), true);
  await page.locator('#plan-item-cancel').click();
  const saved = await json(`/api/plan?month=${month}&language=en`);
  assert.ok(JSON.stringify(saved).includes('Lunch allowance'));
  await page.locator('[data-view="overview"]').click();
  await page.locator('#chart-range').selectOption('7');
  await page.reload();
  await page.locator('#chart-range').waitFor();
  assert.equal(await page.locator('#chart-range').inputValue(), '7');
  assert.deepEqual(errors, []);
  console.log('Real backend browser flow passed');
} catch (error) {
  console.error('Page errors:', errors, 'Page:', await page.locator('body').innerText());
  console.error('Accounts:', await json('/api/accounts'));
  throw error;
} finally {
  await browser.close();
}
