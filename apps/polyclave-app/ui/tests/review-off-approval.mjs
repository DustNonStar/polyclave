// Offline browser check: a gate with no reviews (AI review off) shows the review-off approval explanation, at 1440 and on a 375 px phone.
import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const shaB = 'b'.repeat(40);
const session = { id: 'sfixture', name: 'Fixture workspace', role: 'hub', repo_cwd: 'fixture', profile_id: 'builtin-hub', provider_model: 'default' };
const gate = {
  id: 'g1', run_id: 'r1', ticket_id: 't1', repo_slug: 'org/repo', branch: 'feat/x',
  base_sha: 'c'.repeat(40), head_sha: shaB, pr_number: 42,
  pr_url: 'https://github.com/org/repo/pull/42', status: 'awaiting_human_approval',
  touched_paths: ['src/**'], scope_violations: [], revise_rounds: 0, auto_merge_armed: false,
  updated_at: '2026-11-28T00:00:00Z', review_mode: 'off', reviews: [],
};
const run = (id, status, sha) => ({
  id, ticket_id: 't1', hub_session_id: 'sfixture', worker_session_id: 'w1', request_id: 'q' + id,
  repo_cwd: 'fixture', vendor: 'codex', model: null, instructions: 'run ' + id, context_refs_json: null,
  base_branch: 'main', base_sha: gate.base_sha, status, current_attempt: 1, max_attempts: 5,
  accepted_attempt_id: sha ? 1 : null, detail: null, result_sha: sha, observed_sha: sha, result_source: sha ? 'agent' : null,
  resolution: null, created_at: '2026-11-28T00:00:00Z', updated_at: '2026-11-28T00:00:00Z',
});
// Older Runs that also need a person come first in the run list.
const runs = [run('r0', 'failed', null), run('r9', 'needs_review', 'd'.repeat(40)), run('r1', 'done', shaB)];

async function handle(route) {
  const url = new URL(route.request().url());
  const path = url.pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (route.request().headers()['authorization'] !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/pr-gates') return json([gate]);
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/runs') return json(runs);
    const one = runs.find(r => path === '/api/runs/' + r.id);
    if (one) return json({ run: one, commit: null, evidence: null });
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
  for (const [width, height] of [[1440, 900], [375, 812]]) {
    const page = await browser.newPage({ viewport: { width, height } });
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.route('**/*', handle);
    await page.addInitScript(() => { try { sessionStorage.setItem('pc-session', 'f'.repeat(32)); } catch { /* ignore */ } });
    await page.goto('http://127.0.0.1:4310/?visit=1');
    await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected', null, { timeout: 5000 });
    // Two Runs and the gate wait for a person.
    await page.waitForFunction(() => document.getElementById('needs-count')?.textContent === '3', null, { timeout: 5000 });
    if (width === 375) await page.getByRole('button', { name: 'Workspace', exact: true }).click();
    await page.locator('#needs-you').click();
    await page.locator('.pr-gate-card').waitFor({ state: 'visible', timeout: 5000 });
    assert.match(await page.locator('.pr-gate-card').textContent(), /AI review is off for this PR\. Nothing is merged until you approve this exact SHA; approval merges only if GitHub reports the PR mergeable, and auto-merge is never armed\./);
    assert.equal((await page.locator('[data-focus-key="approve-pr-gate"]').textContent()).trim(), 'Approve bbbbbbb');
    const overflow = await page.evaluate(() => ({ body: document.documentElement.scrollWidth, viewport: innerWidth }));
    assert.equal(overflow.body, width, 'no horizontal overflow on the approval card');
    assert.deepEqual(errors, []);
    await page.close();
    gate.review_mode = 'daily_heterogeneous';
    gate.reviews = [{ reviewer_vendor: 'claude', reviewer_model: 'fixture', reviewed_sha: shaB, verdict: 'approve', comments: 'OK' }];
    const reviewed = await browser.newPage({ viewport: { width, height } });
    await reviewed.route('**/*', handle);
    await reviewed.addInitScript(() => { sessionStorage.setItem('pc-session', 'f'.repeat(32)); });
    await reviewed.goto('http://127.0.0.1:4310/?visit=1');
    await reviewed.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
    if (width === 375) await reviewed.getByRole('button', { name: 'Workspace', exact: true }).click();
    await reviewed.locator('#needs-you').click();
    await reviewed.locator('.pr-gate-card').waitFor({ state: 'visible' });
    const reviewedText = await reviewed.locator('.pr-gate-card').textContent();
    assert.match(reviewedText, /Reviewers approved this exact commit\./);
    assert.doesNotMatch(reviewedText, /AI review is off for this PR/);
    await reviewed.close();
    gate.reviews = [];
    gate.review_mode = 'off';
    console.log('review-off approval card ' + width + 'x' + height + ' ok');
  }
} finally {
  await browser.close();
}
