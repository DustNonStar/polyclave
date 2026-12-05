import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-11-28T01:00:00Z';
const session = {
  id: 's1', name: 's1', role: 'hub', vendor: null, repo_cwd: '/work/polyclave',
  profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '',
  agent_thread_id: null, created_at: time,
};
let run = {
  id: 'r-failed', ticket_id: 't1', hub_session_id: 's1', worker_session_id: 'worker',
  request_id: 'q1', repo_cwd: '/work/polyclave', vendor: 'codex', model: null,
  instructions: 'fix bug', context_refs_json: null, base_branch: 'main',
  base_sha: 'c'.repeat(40), status: 'failed', current_attempt: 1, max_attempts: 5,
  accepted_attempt_id: null, detail: 'tests failed', result_sha: null,
  observed_sha: null, result_source: null, resolution: null,
  created_at: time, updated_at: time,
};
const posted = [];
const withdrawn = [];
let hubMessages = [
  {
    id: 42,
    turn_id: null,
    source: 'user',
    text: 'queued follow-up text',
    reasoning: null,
    metadata: null,
    queued: true,
    created_at: time,
  },
];

async function handle(route) {
  const req = route.request();
  const path = new URL(req.url()).pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (req.headers().authorization !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/sessions/s1/messages') return json(hubMessages);
    if (path === '/api/sessions/s1/messages/42/withdraw' && req.method() === 'POST') {
      withdrawn.push(path);
      const removed = hubMessages.find(m => m.id === 42);
      hubMessages = hubMessages.filter(m => m.id !== 42);
      return json({ text: removed ? removed.text : '' });
    }
    if (path === '/api/runs') return json([run]);
    if (path === '/api/runs/r-failed') return json({ run, commit: null, evidence: null });
    if (path === '/api/runs/r-failed/resolve' && req.method() === 'POST') {
      const body = JSON.parse(req.postData() ?? '{}');
      posted.push(body);
      run = { ...run, resolution: body.decision, result_source: 'user' };
      return json(run);
    }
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
  POLYCLAVE_CHROMIUM ? { executablePath: POLYCLAVE_CHROMIUM }
    : POLYCLAVE_BROWSER_CHANNEL === 'chrome' ? { channel: 'chrome' } : {},
);
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.route('**/*', handle);
  await page.addInitScript(() => { sessionStorage.setItem('pc-session', 'f'.repeat(32)); });
  await page.goto('http://127.0.0.1:4310/?visit=1');
  await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected', null, { timeout: 10000 });
  await page.waitForFunction(() => document.getElementById('needs-count')?.textContent === '1', null, { timeout: 10000 });

  // Needs you opens the failed Run in the Review panel; the button lives there.
  await page.locator('#needs-you').click();
  await page.locator('[data-focus-key="confirm-failure"]').waitFor({ state: 'visible', timeout: 5000 });
  await page.locator('[data-focus-key="decision-note-r-failed"]').fill('accepted failure after inspection');
  await page.locator('[data-focus-key="confirm-failure"]').click();

  // The Review panel re-renders asynchronously; a click can land on a node that
  // is replaced before it fires. Retry until the badge actually moves (a click
  // that missed posts nothing, so at most one POST can land).
  let confirmed = false;
  for (let attempt = 0; attempt < 4 && !confirmed; attempt++) {
    // Only click while nothing has been posted: a click that landed but whose
    // re-render is slow must never be repeated, or two decisions are sent.
    if (posted.length === 0) {
      const btn = page.locator('[data-focus-key="confirm-failure"]');
      if (await btn.count() === 0) break;
      await page.locator('[data-focus-key="decision-note-r-failed"]').fill('accepted failure after inspection');
      await btn.click({ timeout: 5000 }).catch(() => {});
    }
    confirmed = await page.waitForFunction(
      () => document.getElementById('needs-count')?.textContent === '0',
      null, { timeout: 8000 },
    ).then(() => true).catch(() => false);
  }
  assert.equal(confirmed, true, 'confirm failure removes the run from the count');
  assert.equal(posted.length, 1);
  assert.equal(posted[0].decision, 'confirm_failed');
  assert.equal(posted[0].note, 'accepted failure after inspection');

  // A note on a decision opens the "remember this rule" dialog; close it so the
  // tray below stays clickable.
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => !document.getElementById('modal')?.hasAttribute('open'), null, { timeout: 10000 });

  // Task 3: queued message tray shows withdraw button; clicking it withdraws to #prompt.
  await page.locator('[data-focus-key="withdraw-42"]').waitFor({ state: 'visible', timeout: 10000 });
  await page.locator('[data-focus-key="withdraw-42"]').click();
  await page.waitForFunction(() => document.querySelectorAll('#queued-list .queued-item').length === 0, null, { timeout: 10000 });
  await page.waitForFunction(
    () => document.getElementById('prompt')?.value === 'queued follow-up text',
    null, { timeout: 10000 },
  );
  const promptVal = await page.locator('#prompt').inputValue();
  assert.equal(promptVal, 'queued follow-up text');
  assert.deepEqual(withdrawn, ['/api/sessions/s1/messages/42/withdraw']);

  assert.deepEqual(errors, []);
  await page.close();
} finally {
  await browser.close();
}
console.log('hub-hygiene ok');
