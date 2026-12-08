import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-12-08T00:00:00Z';

const longMsg1 = 'Queued message one: ' + 'alpha-segment-'.repeat(22) + 'END-OF-QUEUED-ONE';
const longMsg2 = 'Queued message two: ' + 'beta-segment-'.repeat(22) + 'END-OF-QUEUED-TWO';
assert.ok(longMsg1.length > 300);
assert.ok(longMsg2.length > 300);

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
    live_turn: { id: 22, started_at: time, work_secs: 30, quiet_secs: 1 },
  },
];

const messagesBySession = {
  sA: [
    { id: 1, session_id: 'sA', turn_id: null, source: 'user', client_kind: 'desktop', provider_label: null, text: 'Initial prompt in Alpha', reasoning: null, metadata_json: null, queued: false, created_at: time },
    { id: 2, session_id: 'sA', turn_id: null, source: 'user', client_kind: 'desktop', provider_label: null, text: longMsg1, reasoning: null, metadata_json: null, queued: true, created_at: time },
    { id: 3, session_id: 'sA', turn_id: null, source: 'user', client_kind: 'ios', provider_label: null, text: longMsg2, reasoning: null, metadata_json: null, queued: true, created_at: time },
  ],
  sB: [
    { id: 4, session_id: 'sB', turn_id: null, source: 'user', client_kind: 'desktop', provider_label: null, text: 'Initial prompt in Beta', reasoning: null, metadata_json: null, queued: false, created_at: time },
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

const sseQueue = [];

async function handle(route) {
  const req = route.request();
  const path = new URL(req.url()).pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (req.headers().authorization !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') {
      const body = sseQueue.length ? ': ready\n\n' + sseQueue.splice(0).join('') : ': ready\n\n';
      return route.fulfill({ status: 200, contentType: 'text/event-stream', body });
    }
    if (path === '/api/sessions') return json(sessions);
    const msgMatch = path.match(/^\/api\/sessions\/([^/]+)\/messages$/);
    if (msgMatch) return json(messagesBySession[msgMatch[1]] ?? []);
    if (/^\/api\/sessions\/[^/]+\/memory$/.test(path)) return json([]);
    if (path === '/api/runs') return json(runs);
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
const browser = await chromium.launch(
  POLYCLAVE_CHROMIUM
    ? { executablePath: POLYCLAVE_CHROMIUM }
    : POLYCLAVE_BROWSER_CHANNEL === 'chrome'
      ? { channel: 'chrome' }
      : {},
);

try {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, locale: 'en-US' });
  await context.route('**/*', handle);
  await context.addInitScript(() => {
    sessionStorage.setItem('pc-session', 'f'.repeat(32));
    localStorage.setItem('pc-lang', 'en');
  });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));

  await page.goto('http://127.0.0.1:4310/?visit=1');
  await page.waitForFunction(() => document.getElementById('conn-dot')?.dataset.state === 'online', null, { timeout: 10000 });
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

  // (c) Queue tray shows both >300-char messages in full, with sender and running turn's age.
  await page.locator('#queued-tray').waitFor({ state: 'visible', timeout: 5000 });
  assert.equal(await page.locator('#queued-count').textContent(), '2');
  const queuedTexts = await page.locator('#queued-list .queued-text').allTextContents();
  assert.equal(queuedTexts.length, 2);
  assert.equal(queuedTexts[0], longMsg1);
  assert.equal(queuedTexts[1], longMsg2);
  const senders = await page.locator('#queued-list .queued-sender').allTextContents();
  assert.equal(senders.length, 2);
  assert.match(senders[0], /You/);
  assert.match(senders[1], /You/);
  const queuedSub = await page.locator('#queued-tray .queued-sub').textContent();
  assert.match(queuedSub ?? '', /2 min/, `queued-sub should show running turn age: ${queuedSub}`);
  const wrapStyle = await page.locator('#queued-list .queued-text').first().evaluate(el => {
    const cs = getComputedStyle(el);
    return { whiteSpace: cs.whiteSpace, overflowY: cs.overflowY, scrollHeight: el.scrollHeight, clientHeight: el.clientHeight };
  });
  assert.equal(wrapStyle.whiteSpace, 'pre-wrap');
  assert.equal(wrapStyle.overflowY, 'auto');

  // (a) Live turn streams deltas in session B while session A is open.
  sseQueue.push(
    'event: agent\ndata: ' + JSON.stringify({ run_id: 'sB', message: { kind: 'reasoning_delta', text: 'BETA_THINKING_DELTA' } }) + '\n\n',
    'event: agent\ndata: ' + JSON.stringify({ run_id: 'sB', message: { kind: 'text_delta', text: 'BETA_REPLY_DELTA' } }) + '\n\n',
  );
  await page.locator('[data-focus-key="sess:sB"] .dot--think').waitFor({ state: 'visible', timeout: 10000 });

  const middleTextInA = await page.locator('main.chat').textContent();
  assert.ok(!middleTextInA?.includes('BETA_THINKING_DELTA'), 'B thinking must not appear in A');
  assert.ok(!middleTextInA?.includes('BETA_REPLY_DELTA'), 'B reply must not appear in A');
  assert.equal(await page.locator('#live-reasoning').textContent(), '');
  assert.equal(await page.locator('#stream').textContent(), '');

  // Global Hub view shows nothing from a single session's live turn.
  await page.locator('#global-hub').click();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Global Hub', null, { timeout: 5000 });
  assert.equal(await page.locator('#live').isHidden(), true);
  const middleTextInGlobal = await page.locator('main.chat').textContent();
  assert.ok(!middleTextInGlobal?.includes('BETA_THINKING_DELTA'));
  assert.ok(!middleTextInGlobal?.includes('BETA_REPLY_DELTA'));

  // Switching to B shows B's accumulated live turn.
  await page.locator('[data-focus-key="sess:sB"]').click();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Beta', null, { timeout: 5000 });
  await page.locator('#live').waitFor({ state: 'visible', timeout: 5000 });
  assert.equal(await page.locator('#live-reasoning').textContent(), 'BETA_THINKING_DELTA');
  assert.equal(await page.locator('#stream').textContent(), 'BETA_REPLY_DELTA');

  // Switching back to an idle session clears live DOM text.
  sessions[0].live_turn = null;
  await page.locator('[data-focus-key="sess:sA"]').click();
  await page.waitForFunction(() => document.getElementById('title')?.textContent === 'Hub Alpha', null, { timeout: 5000 });
  assert.equal(await page.locator('#live').isHidden(), true);
  assert.equal(await page.locator('#live-reasoning').textContent(), '');
  assert.equal(await page.locator('#stream').textContent(), '');

  assert.deepEqual(errors, []);
  console.log('chat-session-filter ok');
} finally {
  await browser.close();
}
