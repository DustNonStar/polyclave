// Offline browser check of Stage 3A role presets, review modes (including Off,
// custom max_revise_rounds, and 1-seat/multi-seat blind configs), and PR Gate
// dialog submission at 1440x900 and 375x812 with zero horizontal overflow.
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
let presets = [];
let policy = { mode: 'daily_heterogeneous', blind_seats: [], max_revise_rounds: 3, updated_at: '' };
let puts = [];

async function handle(route) {
  const url = new URL(route.request().url());
  const path = url.pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (route.request().headers()['authorization'] !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/settings/role-presets') { if (route.request().method() === 'PUT') { const body = JSON.parse(route.request().postData()); puts.push(body); presets = presets.filter(p => p.role !== body.role).concat(body); return json(body); } return json(presets); }
    if (path === '/api/settings/review-policy') { if (route.request().method() === 'PUT') { const body = JSON.parse(route.request().postData()); puts.push(body); policy = { ...body, updated_at: '' }; return json(policy); } return json(policy); }
    if (path === '/api/pr-gates') return json([gate]);
    if (path.endsWith('/run') && path.startsWith('/api/pr-gates/') && route.request().method() === 'POST') {
      posts.push({ path, body: JSON.parse(route.request().postData() ?? '{}') });
      gate = { ...gate, id: 'g2', status: 'paused' };
      return json(gate);
    }
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/runs' && route.request().method() === 'POST') {
      const body = JSON.parse(route.request().postData() ?? '{}');
      posts.push({ path, body });
      return json({
        id: 'r-new', ticket_id: body.ticket_id ?? null, hub_session_id: body.hub_session_id, worker_session_id: 'w-new',
        request_id: body.request_id, repo_cwd: body.repo_cwd, vendor: body.vendor, model: body.model ?? null,
        instructions: body.instructions, context_refs_json: null, base_branch: body.base_branch, base_sha: gate.base_sha,
        status: 'running', current_attempt: 1, max_attempts: 5, accepted_attempt_id: null, detail: null,
        result_sha: null, observed_sha: null, result_source: null, resolution: null,
        created_at: '2026-11-28T00:00:00Z', updated_at: '2026-11-28T00:00:00Z',
      });
    }
    if (path === '/api/runs/r-new') {
      return json({
        run: {
          id: 'r-new', ticket_id: null, hub_session_id: 'sfixture', worker_session_id: 'w-new', request_id: 'q-new',
          repo_cwd: 'fixture', vendor: 'mcode', model: null, instructions: 'check minimax', context_refs_json: null,
          base_branch: 'main', base_sha: gate.base_sha, status: 'running', current_attempt: 1, max_attempts: 5,
          accepted_attempt_id: null, detail: null, result_sha: null, observed_sha: null, result_source: null,
          resolution: null, created_at: '2026-11-28T00:00:00Z', updated_at: '2026-11-28T00:00:00Z',
        },
        commit: null,
        evidence: null,
      });
    }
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
    presets = [];
    policy = { mode: 'daily_heterogeneous', blind_seats: [], max_revise_rounds: 3, updated_at: '' };
    puts = [];
    const page = await browser.newPage({ viewport: { width, height } });
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    page.on('console', m => { if (m.type() === 'error') errors.push(m.text()); });
    await page.route('**/*', handle);
    await page.addInitScript(() => { try { sessionStorage.setItem('pc-session', 'f'.repeat(32)); } catch { /* ignore */ } });
    await page.goto('http://127.0.0.1:4310/?visit=1');
    await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected', null, { timeout: 5000 });
    if (width === 375) await page.getByRole('button', { name: 'Workspace', exact: true }).click();
    await page.getByRole('button', { name: /Settings/ }).first().click();
    await page.getByLabel('Reviewer Vendor').selectOption('claude');
    await page.getByLabel('Reviewer Model').fill('custom-model');
    await page.getByLabel('Reviewer Reasoning effort').selectOption('high');
    const presetSaved = page.waitForResponse(r => r.url().endsWith('/api/settings/role-presets') && r.request().method() === 'PUT');
    await page.getByRole('button', { name: 'Save Reviewer' }).click();
    await presetSaved;
    assert.deepEqual(puts.at(-1), { role: 'reviewer', vendor: 'claude', model: 'custom-model', reasoning_effort: 'high', updated_at: '' });
    await page.getByLabel('Worker Vendor').selectOption({ label: 'MiniMax' });
    const workerPresetSaved = page.waitForResponse(r => r.url().endsWith('/api/settings/role-presets') && r.request().method() === 'PUT');
    await page.getByRole('button', { name: 'Save Worker' }).click();
    await workerPresetSaved;
    assert.deepEqual(puts.at(-1), { role: 'worker', vendor: 'mcode', model: null, reasoning_effort: null, updated_at: '' });
    await page.locator('#set-review-mode').getByLabel('Review mode').selectOption('token_saver_blind');
    await page.locator('#set-review-mode').getByLabel('Max revise rounds').fill('5');
    await page.getByRole('button', { name: 'Add review seat' }).click();
    await page.getByRole('button', { name: 'Add review seat' }).click();
    const policySaved = page.waitForResponse(r => r.url().endsWith('/api/settings/review-policy') && r.request().method() === 'PUT');
    await page.getByRole('button', { name: 'Save review mode' }).click();
    await policySaved;
    assert.equal(puts.at(-1).mode, 'token_saver_blind');
    assert.equal(puts.at(-1).max_revise_rounds, 5);
    assert.equal(puts.at(-1).blind_seats.length, 2);
    assert.equal('updated_at' in puts.at(-1), false);
    assert.deepEqual(puts.at(-1).blind_seats.map(s => s.vendor), ['codex', 'claude']);
    await page.getByRole('button', { name: 'Close' }).click();
    await page.reload();
    await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
    if (width === 375) await page.getByRole('button', { name: 'Workspace', exact: true }).click();
    await page.getByRole('button', { name: /Settings/ }).first().click();
    assert.equal(await page.getByLabel('Reviewer Model').inputValue(), 'custom-model');
    assert.equal(await page.getByLabel('Worker Vendor').inputValue(), 'mcode');
    assert.equal(await page.locator('#set-review-mode').getByLabel('Review mode').inputValue(), 'token_saver_blind');
    assert.equal(await page.locator('#set-review-mode').getByLabel('Max revise rounds').inputValue(), '5');
    assert.equal(await page.locator('#set-review-mode').getByLabel('Seat 2 Vendor').inputValue(), 'claude');
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    await page.getByRole('button', { name: 'Close' }).click();
    if (width === 375) await page.getByRole('button', { name: 'Inspect', exact: true }).click();
    await page.locator('[data-focus-key="disp-free"]').click({ timeout: 5000 });
    await page.locator('#dialog-title').waitFor({ state: 'visible', timeout: 5000 });
    await page.locator('.dlg-body').getByRole('radio', { name: 'MiniMax' }).click();
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true, 'no horizontal overflow in dispatch dialog');
    await page.locator('.dlg-body textarea').fill('check minimax');
    const workerDispatched = page.waitForResponse(r => r.url().endsWith('/api/runs') && r.request().method() === 'POST');
    await page.locator('.dlg-foot').getByRole('button', { name: 'Dispatch Worker' }).click();
    await workerDispatched;
    await page.waitForFunction(() => !document.querySelector('dialog')?.open, null, { timeout: 5000 });
    assert.equal(posts.at(-1).path, '/api/runs');
    assert.equal(posts.at(-1).body.vendor, 'mcode');
    posts.length = 0;

    await page.locator('#tab-review').click();
    await page.locator('[data-focus-key="rev-sub-pr_gates"]').click({ timeout: 5000 });
    await page.locator('.pr-gate-card').waitFor({ state: 'visible', timeout: 5000 });

    // The re-run does not POST on its own: it opens the dialog for this gate.
    await page.locator('[data-focus-key="run-pr-gate"]').click();
    await page.locator('#dialog-title').waitFor({ state: 'visible', timeout: 5000 });
    assert.equal(await page.locator('#dialog-title').textContent(), 'Run PR Gate · g1');
    assert.match(await page.locator('.dlg-body').innerText(), /Configured seats \(2\)/);
    assert.deepEqual(posts, [], 'nothing is sent before confirming');
    const fields = page.locator('.dlg-body input');
    assert.equal(await fields.nth(0).inputValue(), 'org/repo', 'repository kept from the gate');
    assert.equal(await fields.nth(1).inputValue(), 'feat/x', 'branch kept from the gate');
    const overflow = await page.evaluate(() => ({ body: document.documentElement.scrollWidth, viewport: innerWidth }));
    assert.equal(overflow.body, width, 'no horizontal overflow with the dialog open');

    // Blind mode with configured blind_seats omits `reviewers` so the server uses policy.blind_seats.
    await page.locator('.dlg-foot').getByRole('button', { name: 'Run PR Gate' }).click();
    await page.waitForFunction(() => !document.querySelector('dialog')?.open, null, { timeout: 5000 });
    assert.equal(posts.length, 1);
    assert.equal(posts[0].path, '/api/pr-gates/g1/run', 'the re-run targets the stopped gate');
    assert.equal(posts[0].body.repo_slug, 'org/repo');
    assert.equal(posts[0].body.branch, 'feat/x');
    assert.equal(posts[0].body.review_mode, 'token_saver_blind');
    assert.equal('reviewers' in posts[0].body, false, 'blind mode uses configured blind_seats');

    // Switching to Off in the dialog sends review_mode: "off" without reviewers.
    await page.locator('[data-focus-key="run-pr-gate"]').click();
    await page.locator('#dialog-title').waitFor({ state: 'visible', timeout: 5000 });
    await page.locator('.dlg-body').getByRole('radio', { name: 'Off' }).click();
    await page.locator('.dlg-foot').getByRole('button', { name: 'Run PR Gate' }).click();
    await page.waitForFunction(() => !document.querySelector('dialog')?.open, null, { timeout: 5000 });
    assert.equal(posts.length, 2);
    assert.equal(posts[1].body.review_mode, 'off');
    assert.equal('reviewers' in posts[1].body, false);

    assert.deepEqual(errors, []);
    console.log('pr gate rerun ' + status + ' ' + width + 'x' + height + ' ok');
    await page.close();
  }
} finally {
  await browser.close();
}
