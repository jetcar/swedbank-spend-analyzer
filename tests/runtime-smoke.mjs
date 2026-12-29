// Runs against an isolated, authenticated Rust container and synthetic database.
import assert from 'node:assert/strict';

const base = process.argv[2] || 'http://127.0.0.1:18080';
const request = (path, options = {}) => fetch(new URL(path, base), { redirect: 'manual', signal: AbortSignal.timeout(10_000), ...options });
const health = await request('/health');
assert.equal(health.status, 200);
assert.equal((await health.json()).database, 'ok');

const status = await request('/auth/status');
assert.equal(status.status, 200);
assert.deepEqual(await status.json(), { enabled: true, authenticated: false, demo: false, email: null, is_admin: false });
assert.equal(status.headers.get('cache-control'), 'no-store');

for (const path of ['/api/accounts', '/api/transactions', '/api/categories', '/api/plan', '/api/sync', '/api/events']) {
  for (const headers of [{}, { 'x-owner-id': 'ci@example.invalid' }, { authorization: 'Bearer invalid' }]) {
    const response = await request(path, { headers });
    assert.equal(response.status, 401, `${path} must reject missing or forged credentials`);
    assert.equal(response.headers.get('cache-control'), 'no-store');
  }
}
const protectedWrite = await request('/api/categories', {
  method: 'POST', headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ name: 'Unauthorized', icon: '❌', month: '2026-11', budget: '0.00', budget_period: 'month' }),
});
assert.equal(protectedWrite.status, 401);

const mcp = await request('/mcp', {
  method: 'POST', headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize', params: {} }),
});
assert.equal(mcp.status, 401);
assert.match(mcp.headers.get('www-authenticate') || '', /Bearer .*resource_metadata=/i);
const metadataResponse = await request('/.well-known/oauth-protected-resource/mcp');
assert.equal(metadataResponse.status, 200);
const metadata = await metadataResponse.json();
assert.equal(metadata.resource, 'https://finance.passi.cloud/mcp');
assert.deepEqual(metadata.authorization_servers, ['https://passi.cloud/openidc']);

const root = await request('/');
assert.equal(root.status, 303);
assert.match(root.headers.get('location') || '', /^\/auth\/start\?.*prompt=none/);
const rootAfterSkip = await request('/', { headers: { cookie: 'finance_sso_skip=1' } });
assert.equal(rootAfterSkip.status, 303);
assert.match(rootAfterSkip.headers.get('location') || '', /^\/auth\/login/);
const login = await request('/auth/login', { headers: { 'if-modified-since': 'Fri, 01 Jan 2100 00:00:00 GMT' } });
assert.equal(login.status, 200);
assert.equal(login.headers.get('cache-control'), 'no-store');
const html = await login.text();
const assets = [...html.matchAll(/(?:src|href)="(\/static\/assets\/[^"?#]+)"/g)].map(match => match[1]);
assert.ok(assets.length >= 3, 'login must use fingerprinted built assets');
for (const asset of assets) {
  const response = await request(asset);
  assert.equal(response.status, 200, asset);
  assert.equal(response.headers.get('cache-control'), 'public, max-age=31536000, immutable');
  assert.equal(response.headers.get('x-content-type-options'), 'nosniff');
}
console.log('Rust container passed: database health, API/write/MCP authentication, OAuth metadata, and frontend cache policy.');
