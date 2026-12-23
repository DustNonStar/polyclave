// Offline browser check of re-running a stopped PR gate. A paused or failed gate
// is re-run through the same dialog that opens one: it keeps the gate's
// repository and branch and names a heterogeneous reviewer again, so the POST
// never relies on repository defaults that hold no heterogeneous reviewer.
import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const shaB = 'b'.repeat(40);
const session = { id: 'sfixture', name: 'Fixture workspace', role: 'hub', repo_cwd: 'fixture', profile_id: 'builtin-hub', provider_model: 'default' };
const stoppedGate = status => ({
  id: 'g1', run_id: 'r1', ticket_id: 't1', repo_slug: 'org/repo', branch: 'feat/x',
  base_sha: 'c'.repeat(40), head_sha: shaB, pr_number: 42,
  pr_url: 'https://github.com/org/repo/pull/42', status,
  touched_paths: ['src/**'], scope_violations: [], revise_rounds: 0, auto_merge_armed: false,
  updated_at: '2026-11-28T00:00:00Z', reviews: [],
});
let gate = stoppedGate('paused');
let posts = [];

async function handle(route) {
  const url = new URL(route.request().url());
  const path = url.pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (route.request().headers()['authorization'] !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/pr-gates') return json([gate]);
    if (path.endsWith('/run') && path.startsWith('/api/pr-gates/') && route.request().method() === 'POST') {
      posts.push({ path, body: JSON.parse(route.request().postData() ?? '{}') });
      gate = { ...gate, id: 'g2', status: 'pending' };
      return json(gate);
    }
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/runs/r1') {
      return json({
        run: {
          id: 'r1', ticket_id: 't1', hub_session_id: 'sfixture', worker_session_id: 'w1', request_id: 'q1',
          repo_cwd: 'fixture', vendor: 'codex', model: null, instructions: 'do it', context_refs_json: null,
          base_branch: 'main', base_sha: gate.base_sha, status: 'done', current_attempt: 1, max_attempts: 5,
          accepted_attempt_id: 1, detail: null, result_sha: shaB, observed_sha: shaB, result_source: 'agent',
          resolution: null, created_at: '2026-11-28T00:00:00Z', updated_at: '2026-11-28T00:00:00Z',
        },
        commit: null,
        evidence: null,
      });
    }
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: '2026-11-28T00:00:00Z' });
    return json([]);
  }
  const file = path === '/' ? 'index.html' : path.slice(1);
  const exact = resolve(root, file);
  if (!exact.startsWith(root + sep)) { await route.fulfill({ status: 403, body: '' }); return; }
  const type = file.endsWith('.css') ? 'text/css' : file.endsWith('.js') ? 'text/javascript' : 'text/html';
  await route.fulfill({ body: await readFile(exact), contentType: type });
}

const { POLYCLAVE_CHROMIUM, POLYCLAVE_BROWSER_CHANNEL } = process.env;
const browser = await chromium.launch(POLYCLAVE_CHROMIUM ? { executablePath: POLYCLAVE_CHROMIUM } : POLYCLAVE_BROWSER_CHANNEL === 'chrome' ? { channel: 'chrome' } : {});
try {
  for (const [width, height, status] of [[1440, 900, 'paused'], [375, 812, 'failed']]) {
    gate = stoppedGate(status);
    posts = [];
    const page = await browser.newPage({ viewport: { width, height } });
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.route('**/*', handle);
    await page.addInitScript(() => { try { sessionStorage.setItem('pc-session', 'f'.repeat(32)); } catch { /* ignore */ } });
    await page.goto('http://127.0.0.1:4310/?visit=1');
    await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected', null, { timeout: 5000 });
    if (width === 375) await page.getByRole('button', { name: 'Inspect', exact: true }).click();
    await page.locator('#tab-review').click();
    await page.locator('[data-focus-key="rev-sub-pr_gates"]').click({ timeout: 5000 });
    await page.locator('.pr-gate-card').waitFor({ state: 'visible', timeout: 5000 });

    // The re-run does not POST on its own: it opens the dialog for this gate.
    await page.locator('[data-focus-key="run-pr-gate"]').click();
    await page.locator('#dialog-title').waitFor({ state: 'visible', timeout: 5000 });
    assert.equal(await page.locator('#dialog-title').textContent(), 'Run PR Gate · g1');
    assert.deepEqual(posts, [], 'nothing is sent before a reviewer is named');
    const fields = page.locator('.dlg-body input');
    assert.equal(await fields.nth(0).inputValue(), 'org/repo', 'repository kept from the gate');
    assert.equal(await fields.nth(1).inputValue(), 'feat/x', 'branch kept from the gate');
    const overflow = await page.evaluate(() => ({ body: document.documentElement.scrollWidth, viewport: innerWidth }));
    assert.equal(overflow.body, width, 'no horizontal overflow with the dialog open');

    await page.locator('.dlg-foot').getByRole('button', { name: 'Run PR Gate' }).click();
    await page.waitForFunction(() => !document.querySelector('dialog')?.open, null, { timeout: 5000 });
    assert.equal(posts.length, 1);
    assert.equal(posts[0].path, '/api/pr-gates/g1/run', 'the re-run targets the stopped gate');
    assert.equal(posts[0].body.repo_slug, 'org/repo');
    assert.equal(posts[0].body.branch, 'feat/x');
    assert.deepEqual(posts[0].body.reviewers, [{ vendor: 'claude', model: 'claude-sonnet-4-6' }], 'a heterogeneous reviewer is named');

    assert.deepEqual(errors, []);
    console.log('pr gate rerun ' + status + ' ' + width + 'x' + height + ' ok');
    await page.close();
  }
} finally {
  await browser.close();
}

// `npm run test:browser` lists its files by name; run the gate kind check here.
await import('./pr-gate-kind.mjs');
