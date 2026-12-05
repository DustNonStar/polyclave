// Offline browser check of Hub stream ordering: messages and Run cards
// interleave by created_at, and a message without created_at never piles
// all Run cards at the end.
import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const t0 = '2026-12-05T00:00:00.000Z';
const t1 = '2026-12-05T00:00:01.000Z';
const t2 = '2026-12-05T00:00:02.000Z';
const t3 = '2026-12-05T00:00:03.000Z';
const t4 = '2026-12-05T00:00:04.000Z';

const session = {
  id: 'sfixture',
  name: 'Fixture workspace',
  role: 'hub',
  repo_cwd: 'fixture',
  profile_id: 'builtin-hub',
  provider_model: 'default',
};

const makeRun = (id, created_at) => ({
  id,
  ticket_id: 't1',
  hub_session_id: 'sfixture',
  worker_session_id: 'w1',
  request_id: 'q' + id,
  repo_cwd: 'fixture',
  vendor: 'codex',
  model: null,
  instructions: 'run ' + id,
  context_refs_json: null,
  base_branch: 'main',
  base_sha: 'c'.repeat(40),
  status: 'done',
  current_attempt: 1,
  max_attempts: 5,
  accepted_attempt_id: 1,
  detail: null,
  result_sha: 'b'.repeat(40),
  observed_sha: 'b'.repeat(40),
  result_source: 'agent',
  resolution: null,
  created_at,
  updated_at: created_at,
});

const runs = [makeRun('r1', t1), makeRun('r2', t3)];

let messages = [];

async function handle(route) {
  const url = new URL(route.request().url());
  const path = url.pathname;
  const json = (body, status = 200) =>
    route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (route.request().headers()['authorization'] !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/sessions/sfixture/messages') return json(messages);
    if (path === '/api/runs') return json(runs);
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: t0 });
    return json([]);
  }
  const file = path === '/' ? 'index.html' : path.slice(1);
  const exact = resolve(root, file);
  if (!exact.startsWith(root + sep)) {
    await route.fulfill({ status: 403, body: '' });
    return;
  }
  const type = file.endsWith('.css') ? 'text/css' : file.endsWith('.js') ? 'text/javascript' : 'text/html';
  await route.fulfill({ body: await readFile(exact), contentType: type });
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
  for (const [width, height] of [[1440, 900], [375, 812]]) {
    const page = await browser.newPage({ viewport: { width, height } });
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.route('**/*', handle);
    await page.addInitScript(() => {
      try {
        sessionStorage.setItem('pc-session', 'f'.repeat(32));
      } catch {
        /* ignore */
      }
    });

    const scenarios = [
      [
        'all messages have created_at',
        [
          { id: 1, turn_id: null, source: 'user', text: 'first prompt', reasoning: null, metadata: null, queued: false, created_at: t0 },
          { id: 2, turn_id: 1, source: 'agent', text: 'middle reply', reasoning: null, metadata: null, queued: false, created_at: t2 },
          { id: 3, turn_id: 2, source: 'agent', text: 'newest reply', reasoning: null, metadata: null, queued: false, created_at: t4 },
        ],
      ],
      [
        'message without created_at does not pile cards at the end',
        [
          { id: 1, turn_id: null, source: 'user', text: 'first prompt', reasoning: null, metadata: null, queued: false },
          { id: 2, turn_id: 1, source: 'agent', text: 'middle reply', reasoning: null, metadata: null, queued: false, created_at: t2 },
          { id: 3, turn_id: 2, source: 'agent', text: 'newest reply', reasoning: null, metadata: null, queued: false, created_at: t4 },
        ],
      ],
    ];

    for (const [label, scenarioMessages] of scenarios) {
      messages = scenarioMessages;
      await page.goto('http://127.0.0.1:4310/?visit=1');
      await page.waitForFunction(
        () => document.getElementById('connection')?.textContent === 'Local daemon connected',
        null,
        { timeout: 5000 },
      );
      // The page selects the only Hub session on load; no click needed.
      await page.waitForFunction(
        () => document.querySelectorAll('#history > article').length === 5,
        null,
        { timeout: 5000 },
      );
      const order = await page.evaluate(() =>
        Array.from(document.querySelectorAll('#history > article')).map(el => {
          if (el.classList.contains('run-card')) {
            return 'run:' + el.querySelector('.run-id')?.textContent?.trim();
          }
          return 'msg:' + el.querySelector('.msg-body')?.textContent?.trim();
        }),
      );
      assert.deepEqual(
        order,
        ['msg:first prompt', 'run:r1', 'msg:middle reply', 'run:r2', 'msg:newest reply'],
        label,
      );
      const lastIsRunCard = await page.evaluate(() =>
        document.querySelector('#history > article:last-child')?.classList.contains('run-card'),
      );
      assert.equal(lastIsRunCard, false, `${label}: newest message must be last, not a run card`);
    }

    assert.deepEqual(errors, []);
    console.log('chat ordering ' + width + 'x' + height + ' ok');
    await page.close();
  }
} finally {
  await browser.close();
}
