import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-12-08T00:00:00Z';

const longMsg1 = 'Queued message one: ' + 'alpha-segment-'.repeat(22) + 'END-OF-QUEUED-ONE';
const longMsg2 = 'Queued message two: ' + 'beta-segment-'.repeat(22) + 'END-OF-QUEUED-TWO';
assert.ok(longMsg1.length > 300);
assert.ok(longMsg2.length > 300);

// Both sessions intentionally share turn id 11 with different work_secs so
// liveAnchor/liveTiming must key by sessionId as well as turnId.
const sessions = [
  {
    id: 'sA', name: 'Hub Alpha', role: 'hub', vendor: null, repo_cwd: '/work/alpha',
    profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null,
    created_at: time,
    live_turn: { id: 11, started_at: time, work_secs: 125, quiet_secs: 4 },
  },
  {
    id: 'sB', name: 'Hub Beta', role: 'hub', vendor: null, repo_cwd: '/work/beta',
    profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null,
    created_at: time,
    live_turn: { id: 11, started_at: time, work_secs: 30, quiet_secs: 1 },
  },
];

const messagesBySession = {
  sA: [
    { id: 1, turn_id: null, source: 'user', provider_label: null, text: 'Initial prompt in Alpha', reasoning: null, metadata: null, queued: false, created_at: time },
    { id: 2, turn_id: null, source: 'user', provider_label: null, text: longMsg1, reasoning: null, metadata: null, queued: true, created_at: time },
    { id: 3, turn_id: null, source: 'user', provider_label: null, text: longMsg2, reasoning: null, metadata: null, queued: true, created_at: time },
  ],
  sB: [
    { id: 4, turn_id: null, source: 'user', provider_label: null, text: 'Initial prompt in Beta', reasoning: null, metadata: null, queued: false, created_at: time },
  ],
};

const runs = ['codex', 'claude', 'agy', 'dsh'].map((vendor, idx) => ({
  id: `run-${vendor}`,
  ticket_id: 't1',
  hub_session_id: 'sA',
  worker_session_id: `w-${vendor}`,
  request_id: `req-${vendor}`,
  repo_cwd: '/work/alpha',
  vendor,
  model: `${vendor}-model`,
  instructions: `Task for ${vendor}`,
  context_refs_json: null,
  base_branch: 'main',
  base_sha: '1'.repeat(40),
  status: 'done',
  current_attempt: 1,
  max_attempts: 3,
  accepted_attempt_id: null,
  detail: null,
  result_sha: '2'.repeat(40),
  observed_sha: '2'.repeat(40),
  result_source: 'agent',
  resolution: null,
  created_at: `2026-12-08T00:00:0${idx + 1}Z`,
  updated_at: `2026-12-08T00:00:0${idx + 1}Z`,
}));

const clients = new Set();
let sseConnectCount = 0;
let syncCount = 0;
let sBMessageCount = 0;
let eventSeq = 0;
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

function pushSse(chunk) {
  for (const c of clients) {
    if (!c.destroyed && !c.writableEnded) c.write(chunk);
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
    for await (const _ of req) { /* drain */ }
    if (path === '/api/sessions') {
      syncCount++;
      const snapshot = sessions.map(s => ({ ...s }));
      notifyWaiters();
      return json(snapshot);
    }
    const msgMatch = path.match(/^\/api\/sessions\/([^/]+)\/messages$/);
    if (msgMatch) {
      const sid = msgMatch[1];
      if (sid === 'sB') sBMessageCount++;
      notifyWaiters();
      return json(messagesBySession[sid] ?? []);
    }
    if (/^\/api\/sessions\/[^/]+\/memory$/.test(path)) return json([]);
    if (path === '/api/runs') return json(runs);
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
const browser = await chromium.launch(
  POLYCLAVE_CHROMIUM
    ? { executablePath: POLYCLAVE_CHROMIUM }
    : POLYCLAVE_BROWSER_CHANNEL === 'chrome'
      ? { channel: 'chrome' }
      : {},
);

try {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, locale: 'en-US' });
  await context.addInitScript(() => {
    sessionStorage.setItem('pc-session', 'f'.repeat(32));
    localStorage.setItem('pc-lang', 'en');
  });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));

  await page.goto(origin + '/?visit=1');
  await page.waitForFunction(() => document.getElementById('conn-dot')?.dataset.state === 'online', null, { timeout: 10000 });
  await waitFor(() => sseConnectCount >= 1, 5000, 'initial sse connection');
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Alpha', null, { timeout: 10000 });

  // (b) Runs of all four vendors show Codex, Claude, Antigravity and DeepSeek.
  const expectedVendors = [
    ['codex', 'Codex'],
    ['claude', 'Claude'],
    ['agy', 'Antigravity'],
    ['dsh', 'DeepSeek'],
  ];
  for (const [vendor, label] of expectedVendors) {
    const tag = page.locator(`.run-card .vendor-tag[data-vendor="${vendor}"]`);
    assert.equal((await tag.textContent())?.trim(), label, `vendor ${vendor} should label as ${label}`);
  }

  // (c) Queue tray shows both >300-char messages in full, with exact sender and running turn's age.
  await page.locator('#queued-tray').waitFor({ state: 'visible', timeout: 5000 });
  assert.equal(await page.locator('#queued-count').textContent(), '2');
  const queuedTexts = await page.locator('#queued-list .queued-text').allTextContents();
  assert.equal(queuedTexts.length, 2);
  assert.equal(queuedTexts[0], longMsg1);
  assert.equal(queuedTexts[1], longMsg2);
  const senders = await page.locator('#queued-list .queued-sender').allTextContents();
  assert.deepEqual(senders, ['You', 'You']);
  const queuedSub = await page.locator('#queued-tray .queued-sub').textContent();
  assert.match(queuedSub ?? '', /2 min/, `queued-sub should show running turn age: ${queuedSub}`);
  const timingInA = await page.locator('#live-timing').textContent();
  assert.match(timingInA ?? '', /working 2 min/, `session A timing should show 2 min: ${timingInA}`);
  const wrapStyle = await page.locator('#queued-list .queued-text').first().evaluate(el => {
    const cs = getComputedStyle(el);
    return { whiteSpace: cs.whiteSpace, overflowY: cs.overflowY, scrollHeight: el.scrollHeight, clientHeight: el.clientHeight };
  });
  assert.equal(wrapStyle.whiteSpace, 'pre-wrap');
  assert.equal(wrapStyle.overflowY, 'auto');

  // (a1) Live turn streams deltas in session B while session A is open.
  pushSse(
    'event: agent\ndata: ' + JSON.stringify({ run_id: 'sB', message: { kind: 'reasoning_delta', text: 'BETA_THINKING_DELTA' } }) + '\n\n' +
    'event: agent\ndata: ' + JSON.stringify({ run_id: 'sB', message: { kind: 'text_delta', text: 'BETA_REPLY_DELTA' } }) + '\n\n',
  );
  await page.waitForFunction(() => Boolean(document.querySelector('[data-focus-key="sess:sB"] .dot--think')), null, { timeout: 10000 });

  const middleColumnInA = page.locator('main.conversation');
  assert.equal(await middleColumnInA.count(), 1, 'conversation column must exist');
  const middleTextInA = await middleColumnInA.textContent();
  assert.ok(!middleTextInA?.includes('BETA_THINKING_DELTA'), 'B thinking must not appear in A');
  assert.ok(!middleTextInA?.includes('BETA_REPLY_DELTA'), 'B reply must not appear in A');
  assert.equal(await page.locator('#live-reasoning').textContent(), '');
  assert.equal(await page.locator('#stream').textContent(), '');

  // (a2) Switching to B shows B's accumulated live turn and B's own timing despite shared turn id 11.
  await page.locator('[data-focus-key="sess:sB"]').click();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Beta', null, { timeout: 5000 });
  await page.waitForFunction(
    () => !document.getElementById('live')?.hidden &&
      document.getElementById('live-reasoning')?.textContent === 'BETA_THINKING_DELTA' &&
      document.getElementById('stream')?.textContent === 'BETA_REPLY_DELTA',
    null,
    { timeout: 5000 },
  );
  const timingInB = await page.locator('#live-timing').textContent();
  assert.match(timingInB ?? '', /working [3-5]\d s/, `session B must use its own work_secs for shared turn id 11: ${timingInB}`);

  // (a3) Switching from streaming B to Global Hub hides #live and clears stale #stream/#live-reasoning DOM text.
  await page.locator('#global-hub').click();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Global Hub', null, { timeout: 5000 });
  assert.equal(await page.locator('#live').isHidden(), true);
  assert.equal(await page.locator('#live-reasoning').textContent(), '');
  assert.equal(await page.locator('#stream').textContent(), '');
  const middleColumnInGlobal = page.locator('main.conversation');
  assert.equal(await middleColumnInGlobal.count(), 1, 'conversation column must exist in Global Hub');
  const middleTextInGlobal = await middleColumnInGlobal.textContent();
  assert.ok(!middleTextInGlobal?.includes('BETA_THINKING_DELTA'));
  assert.ok(!middleTextInGlobal?.includes('BETA_REPLY_DELTA'));

  // (a4) Re-open streaming B, sync A to idle (live_turn = null), then switch to idle A: clears stale live DOM text.
  await page.locator('[data-focus-key="sess:sB"]').click();
  await page.waitForFunction(
    () => document.getElementById('title')?.textContent === 'Hub Beta' &&
      !document.getElementById('live')?.hidden &&
      document.getElementById('stream')?.textContent === 'BETA_REPLY_DELTA',
    null,
    { timeout: 5000 },
  );
  sessions[0].live_turn = null;
  const nextSync = syncCount + 1;
  const nextSBMsg = sBMessageCount + 1;
  const syncDone = waitFor(() => syncCount >= nextSync && sBMessageCount >= nextSBMsg, 5000, 'sync clearing sA live_turn');
  const seq = ++eventSeq;
  pushSse('event: change\nid: ' + seq + '\ndata: ' + JSON.stringify({ seq, topic: 'turn', entity_id: '11', payload: {}, created_at: time }) + '\n\n');
  await syncDone;

  await page.locator('[data-focus-key="sess:sA"]').click();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Alpha', null, { timeout: 5000 });
  await page.waitForFunction(
    () => Boolean(document.getElementById('live')?.hidden) &&
      document.getElementById('live-reasoning')?.textContent === '' &&
      document.getElementById('stream')?.textContent === '',
    null,
    { timeout: 5000 },
  );
  assert.equal(await page.locator('#queued-tray .queued-sub').textContent(), 'Sends after the current turn finishes');

  assert.deepEqual(errors, []);
  console.log('chat-session-filter ok');
} finally {
  await browser.close();
  for (const c of clients) c.end();
  server.closeAllConnections?.();
  await new Promise(r => server.close(r));
}
