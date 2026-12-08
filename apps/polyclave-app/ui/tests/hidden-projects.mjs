import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-12-08T00:00:00Z';
const initialSessions = [
  { id: 's1', name: 'Hub Alpha', role: 'hub', vendor: null, repo_cwd: '/work/alpha', profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null, created_at: time },
  { id: 's2', name: 'Hub Beta', role: 'hub', vendor: null, repo_cwd: '/work/beta', profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null, created_at: time },
  { id: 's3', name: 'Hub Gamma', role: 'hub', vendor: null, repo_cwd: '/work/gamma', profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null, created_at: time },
];
const sessions = [];
const runs = [];
const hiddenReviewRun = {
  id: 'r-hidden',
  ticket_id: 't-hidden',
  hub_session_id: 's1',
  worker_session_id: 'w-hidden',
  request_id: 'req-hidden',
  repo_cwd: '/work/alpha',
  vendor: 'codex',
  model: 'default',
  instructions: 'Hidden project run',
  context_refs_json: null,
  base_branch: 'main',
  base_sha: '1'.repeat(40),
  status: 'needs_review',
  current_attempt: 1,
  max_attempts: 3,
  accepted_attempt_id: null,
  detail: null,
  result_sha: '2'.repeat(40),
  observed_sha: '2'.repeat(40),
  result_source: 'agent',
  resolution: null,
  created_at: time,
  updated_at: time,
};
const messagesBySession = {
  s1: [{ id: 1, turn_id: null, source: 'user', text: 'alpha msg', reasoning: null, metadata: null, queued: false, created_at: time }],
  s2: [{ id: 2, turn_id: null, source: 'user', text: 'beta msg', reasoning: null, metadata: null, queued: false, created_at: time }],
  s3: [{ id: 3, turn_id: null, source: 'user', text: 'gamma msg', reasoning: null, metadata: null, queued: false, created_at: time }],
};

let hidden = [];
const requests = [];
const clients = new Set();
let syncCount = 0;
let sseConnectCount = 0;
let s1MessageCount = 0;
let s3MessageCount = 0;
let hiddenGetCount = 0;
let eventSeq = 0;
let holdNextHiddenGet = false;
let heldHiddenResolve = null;
let holdNextRunsGets = 0;
const heldRunsResolves = [];
const waiters = [];

function notifyWaiters() {
  for (let i = waiters.length - 1; i >= 0; i--) {
    const w = waiters[i];
    if (w.pred()) {
      waiters.splice(i, 1);
      w.resolve();
    }
  }
}

function waitFor(pred, ms, label) {
  if (pred()) return Promise.resolve();
  return new Promise((resolveWait, rejectWait) => {
    let entry;
    const timer = setTimeout(() => {
      const idx = waiters.indexOf(entry);
      if (idx !== -1) waiters.splice(idx, 1);
      rejectWait(new Error(`Timed out after ${ms}ms waiting for ${label}`));
    }, ms);
    entry = {
      pred,
      resolve: () => {
        clearTimeout(timer);
        resolveWait();
      },
    };
    waiters.push(entry);
  });
}

function pushChange() {
  const seq = ++eventSeq;
  const frame = 'event: change\nid: ' + seq + '\ndata: ' + JSON.stringify({
    seq, topic: 'session', entity_id: 's1', payload: {}, created_at: time,
  }) + '\n\n';
  for (const c of clients) {
    if (!c.destroyed && !c.writableEnded) c.write(frame);
  }
}

const server = createServer(async (req, res) => {
  const path = new URL(req.url ?? '/', 'http://127.0.0.1').pathname;
  const json = (body, status = 200) => {
    res.writeHead(status, { 'content-type': 'application/json', 'cache-control': 'no-store' });
    res.end(JSON.stringify(body));
  };
  if (path.startsWith('/api/')) {
    if (req.headers.authorization !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') {
      res.writeHead(200, { 'content-type': 'text/event-stream' });
      res.write(': ready\n\n');
      clients.add(res);
      sseConnectCount++;
      notifyWaiters();
      res.on('close', () => clients.delete(res));
      return;
    }
    let bodyText = '';
    for await (const chunk of req) bodyText += chunk;
    requests.push({ method: req.method ?? 'GET', path });
    if (path === '/api/settings/hidden-projects') {
      if (req.method === 'PUT') {
        const body = JSON.parse(bodyText || '{}');
        hidden = body.hidden ? [...new Set([...hidden, body.repo_cwd])] : hidden.filter(p => p !== body.repo_cwd);
        notifyWaiters();
        return json(hidden);
      }
      if (holdNextHiddenGet) {
        holdNextHiddenGet = false;
        const snapshot = [...hidden];
        await new Promise(resolveHold => {
          heldHiddenResolve = () => resolveHold(snapshot);
          notifyWaiters();
        });
        hiddenGetCount++;
        notifyWaiters();
        return json(snapshot);
      }
      hiddenGetCount++;
      notifyWaiters();
      return json(hidden);
    }
    if (path === '/api/sessions') {
      syncCount++;
      const snapshot = sessions.map(s => ({ ...s }));
      notifyWaiters();
      return json(snapshot);
    }
    const msgMatch = path.match(/^\/api\/sessions\/([^/]+)\/messages$/);
    if (msgMatch) {
      const sid = msgMatch[1];
      if (sid === 's1') s1MessageCount++;
      if (sid === 's3') s3MessageCount++;
      const payload = messagesBySession[sid] ?? [];
      notifyWaiters();
      return json(payload);
    }
    if (/^\/api\/sessions\/[^/]+\/memory$/.test(path)) return json([]);
    if (path === '/api/runs') {
      if (holdNextRunsGets > 0) {
        holdNextRunsGets--;
        await new Promise(resolveHold => {
          heldRunsResolves.push(resolveHold);
          notifyWaiters();
        });
      }
      return json(runs);
    }
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: time });
    return json([]);
  }
  try {
    const file = path === '/' ? 'index.html' : path.slice(1);
    const exact = resolve(root, file);
    if (!exact.startsWith(root + sep)) return json({}, 403);
    const type = file.endsWith('.css') ? 'text/css' : file.endsWith('.js') ? 'text/javascript' : 'text/html';
    res.writeHead(200, { 'content-type': type });
    res.end(await readFile(exact));
  } catch {
    res.writeHead(404).end();
  }
});

await new Promise(r => server.listen(0, '127.0.0.1', r));
const origin = 'http://127.0.0.1:' + server.address().port;

const { POLYCLAVE_CHROMIUM, POLYCLAVE_BROWSER_CHANNEL } = process.env;
const browser = await chromium.launch(POLYCLAVE_CHROMIUM ? { executablePath: POLYCLAVE_CHROMIUM } : POLYCLAVE_BROWSER_CHANNEL === 'chrome' ? { channel: 'chrome' } : {});
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));

  // Empty first sync leaves Global Hub false (welcome state) so the first registered project lands in its Hub.
  await page.goto(origin + '/?visit=1');
  await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
  await waitFor(() => sseConnectCount >= 1, 5000, 'initial sse connection');
  assert.equal(await page.locator('#title').textContent(), 'Workspace Hub');
  assert.equal(await page.locator('.welcome h2').textContent(), 'A local place to coordinate your agents');

  sessions.push(...initialSessions);
  const firstSync = syncCount + 1;
  const firstMsg = s1MessageCount + 1;
  const firstDone = waitFor(() => syncCount >= firstSync && s1MessageCount >= firstMsg, 5000, 'first project sync');
  pushChange();
  await firstDone;
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Alpha');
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

  // Trigger 3 real syncs via SSE change frames and verify s1 messages/memory are never requested.
  const reqStart = requests.length;
  for (let i = 0; i < 3; i++) {
    const nextSync = syncCount + 1;
    const nextMsg = s3MessageCount + 1;
    const done = waitFor(() => syncCount >= nextSync && s3MessageCount >= nextMsg, 5000, `post-hide sync ${i + 1}`);
    pushChange();
    await done;
  }
  const afterHideReqs = requests.slice(reqStart);
  assert.equal(
    afterHideReqs.filter(r => r.path === '/api/sessions/s1/messages' || r.path === '/api/sessions/s1/memory').length,
    0,
    'hidden session messages/memory must not be requested after hiding',
  );

  // (b) Reload with hidden project (/work/alpha -> s1) first in session list.
  await page.evaluate(() => localStorage.removeItem('pc-selected'));
  requests.length = 0;
  const sseBeforeReload1 = sseConnectCount;
  await page.reload();
  await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
  await waitFor(() => sseConnectCount >= sseBeforeReload1 + 1, 5000, 'sse after reload 1');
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
  const sseBeforeReload2 = sseConnectCount;
  await page.reload();
  await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
  await waitFor(() => sseConnectCount >= sseBeforeReload2 + 1, 5000, 'sse after reload 2');
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Gamma');
  assert.equal(
    requests.filter(r => r.path === '/api/sessions/s1/messages' || r.path === '/api/sessions/s1/memory').length,
    0,
  );

  // Sync starvation regression: an older sync completing while a newer sync is still in flight must apply.
  holdNextRunsGets = 2;
  sessions[2].name = 'Hub Gamma One';
  const syncBeforeHeld1 = syncCount;
  const held1 = waitFor(() => heldRunsResolves.length >= 1 && syncCount >= syncBeforeHeld1 + 1, 5000, 'held sync 1');
  pushChange();
  await held1;

  sessions[2].name = 'Hub Gamma Two';
  const syncBeforeHeld2 = syncCount;
  const held2 = waitFor(() => heldRunsResolves.length >= 2 && syncCount >= syncBeforeHeld2 + 1, 5000, 'held sync 2');
  pushChange();
  await held2;

  heldRunsResolves.shift()();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Gamma One', null, { timeout: 5000 });
  heldRunsResolves.shift()();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Gamma Two', null, { timeout: 5000 });

  sessions[2].name = 'Hub Gamma';
  const restoreSync = syncCount + 1;
  const restoreMsg = s3MessageCount + 1;
  const restoreDone = waitFor(() => syncCount >= restoreSync && s3MessageCount >= restoreMsg, 5000, 'restore Hub Gamma');
  pushChange();
  await restoreDone;
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Gamma');

  // (c) Global Hub overview has no card for the hidden project (/work/alpha), and Global Hub Topology/Needs-you hide its runs.
  runs.push(hiddenReviewRun);
  const runSyncTarget = syncCount + 1;
  const runMsgTarget = s3MessageCount + 1;
  const runDone = waitFor(() => syncCount >= runSyncTarget && s3MessageCount >= runMsgTarget, 5000, 'sync with hidden run');
  pushChange();
  await runDone;

  await page.locator('#global-hub').click();
  await page.locator('.overview').waitFor({ state: 'visible' });
  assert.equal(await page.locator('.overview .card').count(), 2);
  assert.equal(await page.locator('[data-focus-key="ov-s1"]').count(), 0);
  assert.equal(await page.locator('[data-focus-key="ov-s2"]').count(), 1);
  assert.equal(await page.locator('[data-focus-key="ov-s3"]').count(), 1);
  assert.equal(await page.locator('#needs-count').isHidden(), true);
  assert.equal(await page.locator(`.topo-node[data-node="${hiddenReviewRun.id}"]`).count(), 0);
  runs.length = 0;

  // (d) "Show" puts /work/alpha back even if an older in-flight sync returns stale hidden list,
  //     and it remains in the sidebar across the next two syncs.
  holdNextHiddenGet = true;
  const syncBeforeHeldHidden = syncCount;
  const enteredHeldHidden = waitFor(() => Boolean(heldHiddenResolve) && syncCount >= syncBeforeHeldHidden + 1, 5000, 'held hidden-projects GET');
  pushChange();
  await enteredHeldHidden;

  await page.locator('#usage').click();
  const row = page.locator('#set-projects .project-setting[data-repo="/work/alpha"]');
  await row.locator('[data-project-toggle]').click();
  await page.waitForFunction(() => document.querySelectorAll('.project-head[title="/work/alpha"]').length === 1);

  const afterShowSyncs = syncCount;
  const hiddenGetBeforeRelease = hiddenGetCount;
  const staleGetDone = waitFor(() => hiddenGetCount >= hiddenGetBeforeRelease + 1, 5000, 'stale hidden GET completion');
  heldHiddenResolve();
  heldHiddenResolve = null;
  await staleGetDone;

  for (let i = 1; i <= 2; i++) {
    const targetSync = afterShowSyncs + i;
    const targetHiddenGet = hiddenGetCount + 1;
    const done = waitFor(() => syncCount >= targetSync && hiddenGetCount >= targetHiddenGet, 5000, `post-show sync ${i}`);
    pushChange();
    await done;
  }
  await page.waitForFunction(
    () => document.querySelectorAll('.project-head[title="/work/alpha"]').length === 1 && document.getElementById('project-count')?.textContent === '3',
    null,
    { timeout: 5000 },
  );
  assert.equal(await page.locator('.project-head[title="/work/alpha"]').count(), 1);
  assert.equal(await page.locator('#project-count').textContent(), '3');
  assert.deepEqual(errors, []);
  console.log('hidden-projects ok');
} finally {
  if (heldHiddenResolve) heldHiddenResolve();
  while (heldRunsResolves.length) heldRunsResolves.shift()();
  await browser.close();
  for (const c of clients) c.end();
  server.closeAllConnections?.();
  await new Promise(r => server.close(r));
}
