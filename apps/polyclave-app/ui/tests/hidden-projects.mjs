import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-12-08T00:00:00Z';
const sessions = [
  { id: 's1', name: 'Hub Alpha', role: 'hub', vendor: null, repo_cwd: '/work/alpha', profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null, created_at: time },
  { id: 's2', name: 'Hub Beta', role: 'hub', vendor: null, repo_cwd: '/work/beta', profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null, created_at: time },
  { id: 's3', name: 'Hub Gamma', role: 'hub', vendor: null, repo_cwd: '/work/gamma', profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null, created_at: time },
];
const messagesBySession = {
  s1: [{ id: 1, turn_id: null, source: 'user', text: 'alpha msg', reasoning: null, metadata: null, queued: false, created_at: time }],
  s2: [{ id: 2, turn_id: null, source: 'user', text: 'beta msg', reasoning: null, metadata: null, queued: false, created_at: time }],
  s3: [{ id: 3, turn_id: null, source: 'user', text: 'gamma msg', reasoning: null, metadata: null, queued: false, created_at: time }],
};

let hidden = [];
const requests = [];
let syncCount = 0;
let holdNextHiddenGet = false;
let heldHiddenResolve = null;

async function handle(route) {
  const req = route.request();
  const path = new URL(req.url()).pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (req.headers().authorization !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    requests.push({ method: req.method(), path });
    if (path === '/api/settings/hidden-projects') {
      if (req.method() === 'PUT') {
        const body = req.postDataJSON();
        hidden = body.hidden ? [...new Set([...hidden, body.repo_cwd])] : hidden.filter(p => p !== body.repo_cwd);
        return json(hidden);
      }
      if (holdNextHiddenGet) {
        holdNextHiddenGet = false;
        const snapshot = [...hidden];
        await new Promise(resolveHold => { heldHiddenResolve = () => resolveHold(snapshot); });
        return json(snapshot);
      }
      return json(hidden);
    }
    if (path === '/api/sessions') { syncCount++; return json(sessions); }
    const msgMatch = path.match(/^\/api\/sessions\/([^/]+)\/messages$/);
    if (msgMatch) return json(messagesBySession[msgMatch[1]] ?? []);
    if (/^\/api\/sessions\/[^/]+\/memory$/.test(path)) return json([]);
    if (path === '/api/runs') return json([]);
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: time });
    return json([]);
  }
  const file = path === '/' ? 'index.html' : path.slice(1);
  const exact = resolve(root, file);
  if (!exact.startsWith(root + sep)) return route.fulfill({ status: 403, body: '' });
  const type = file.endsWith('.css') ? 'text/css' : file.endsWith('.js') ? 'text/javascript' : 'text/html';
  return route.fulfill({ body: await readFile(exact), contentType: type });
}

const { POLYCLAVE_CHROMIUM, POLYCLAVE_BROWSER_CHANNEL } = process.env;
const browser = await chromium.launch(POLYCLAVE_CHROMIUM ? { executablePath: POLYCLAVE_CHROMIUM } : POLYCLAVE_BROWSER_CHANNEL === 'chrome' ? { channel: 'chrome' } : {});
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.route('**/*', handle);
  await page.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));
  await page.goto('http://127.0.0.1:4310/?visit=1');
  await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
  await page.waitForFunction(() => document.getElementById('project-count')?.textContent === '3');

  // (a) Select s3 (last visible choice), then s1, then hide s1's project (/work/alpha).
  await page.locator('[data-focus-key="sess:s3"]').click();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Gamma');
  await page.locator('[data-focus-key="sess:s1"]').click();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Alpha');

  await page.locator('.project-hide[data-repo="/work/alpha"]').click();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Gamma');
  assert.equal(await page.locator('[data-focus-key="sess:s3"]').getAttribute('aria-pressed'), 'true');
  assert.equal(await page.locator('.project-head[title="/work/alpha"]').count(), 0);

  const reqStart = requests.length;
  const syncStart = syncCount;
  await page.waitForTimeout(2100);
  assert.ok(syncCount >= syncStart + 4, `expected live syncs during 2.1s window, got ${syncCount - syncStart}`);
  const afterHideReqs = requests.slice(reqStart);
  assert.equal(
    afterHideReqs.filter(r => r.path === '/api/sessions/s1/messages' || r.path === '/api/sessions/s1/memory').length,
    0,
    'hidden session messages/memory must not be requested after hiding',
  );

  // (b) Reload with hidden project (/work/alpha -> s1) first in session list.
  await page.evaluate(() => localStorage.removeItem('pc-selected'));
  requests.length = 0;
  await page.reload();
  await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Beta');
  assert.equal(await page.locator('[data-focus-key="sess:s2"]').getAttribute('aria-pressed'), 'true');
  assert.equal(
    requests.filter(r => r.path === '/api/sessions/s1/messages' || r.path === '/api/sessions/s1/memory').length,
    0,
    'reload must not request messages/memory for hidden first session',
  );

  // Also verify last visible selection is remembered across reload when still visible.
  await page.locator('[data-focus-key="sess:s3"]').click();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Gamma');
  requests.length = 0;
  await page.reload();
  await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Gamma');
  assert.equal(
    requests.filter(r => r.path === '/api/sessions/s1/messages' || r.path === '/api/sessions/s1/memory').length,
    0,
  );

  // (c) Global Hub overview has no card for the hidden project (/work/alpha).
  await page.locator('#global-hub').click();
  await page.locator('.overview').waitFor({ state: 'visible' });
  assert.equal(await page.locator('.overview .card').count(), 2);
  assert.equal(await page.locator('[data-focus-key="ov-s1"]').count(), 0);
  assert.equal(await page.locator('[data-focus-key="ov-s2"]').count(), 1);
  assert.equal(await page.locator('[data-focus-key="ov-s3"]').count(), 1);

  // (d) "Show" puts /work/alpha back even if an older in-flight sync returns stale hidden list,
  //     and it remains in the sidebar across the next two syncs.
  holdNextHiddenGet = true;
  await page.waitForFunction(() => true);
  while (!heldHiddenResolve) await page.waitForTimeout(20);
  await page.locator('#usage').click();
  const row = page.locator('#set-projects .project-setting[data-repo="/work/alpha"]');
  await row.locator('[data-project-toggle]').click();
  await page.waitForFunction(() => document.querySelectorAll('.project-head[title="/work/alpha"]').length === 1);
  const afterShowSyncs = syncCount;
  heldHiddenResolve();
  heldHiddenResolve = null;
  while (syncCount < afterShowSyncs + 2) await page.waitForTimeout(50);
  assert.equal(await page.locator('.project-head[title="/work/alpha"]').count(), 1);
  assert.equal(await page.locator('#project-count').textContent(), '3');
  assert.deepEqual(errors, []);
  console.log('hidden-projects ok');
} finally {
  if (heldHiddenResolve) heldHiddenResolve();
  await browser.close();
}
