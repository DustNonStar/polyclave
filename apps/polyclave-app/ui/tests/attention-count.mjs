import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-11-28T01:00:00Z', earlier = '2026-11-28T00:00:00Z', later = '2026-11-28T02:00:00Z';
const session = (id, repo_cwd) => ({ id, name: id, role: 'hub', vendor: null, repo_cwd, profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null, created_at: time });
const sessions = [session('visible', '/work/polyclave'), session('hidden', '/scratch/repo')];
const run = (id, status = 'done', resolution = null, hidden = false) => ({
  id, ticket_id: 't1', hub_session_id: hidden ? 'hidden' : 'visible', worker_session_id: 'worker', request_id: 'q' + id,
  repo_cwd: hidden ? '/scratch/repo' : '/work/polyclave', vendor: 'codex', model: null, instructions: id,
  context_refs_json: null, base_branch: 'main', base_sha: 'c'.repeat(40), status, current_attempt: 1, max_attempts: 5,
  accepted_attempt_id: null, detail: null, result_sha: null, observed_sha: null, result_source: null,
  resolution, created_at: time, updated_at: time,
});
const runs = [
  run('resolved', 'failed', 'fail'), // Resolved failure is excluded.
  run('unresolved', 'failed'), // Unresolved failure counts.
  run('review', 'needs_review', 'accept'), // Review counts despite resolution.
  ...['approval', 'scope', 'escalated', 'superseded', 'pending', 'old-merge', 'alone'].map(id => run(id)),
  run('hidden-run', 'failed', null, true), // Hidden failure returns when shown.
];
// A waiting council counts.
const council = { id: 'c1', ticket_id: null, repo_cwd: '/work/polyclave', level: 'detail', status: 'awaiting_user', prompt: 'Decision', escalation_reasons: [], chosen_label: null, decision_note: null, proposals: [], created_at: time, decided_at: null };
const gate = (id, run_id, status, updated_at = time) => ({
  id, run_id, ticket_id: 't1', repo_slug: 'org/repo', branch: 'feat/x', base_sha: 'c'.repeat(40), head_sha: 'b'.repeat(40),
  pr_number: 42, pr_url: 'https://github.com/org/repo/pull/42', status, status_detail: null, scope_violations: [],
  revise_rounds: 0, auto_merge_armed: false, review_mode: null, scm_policy: null, merger_login: null,
  escalation_report: null, escalation_route: null, reviews: [], updated_at,
});
const gates = [
  gate('approval', 'approval', 'awaiting_human_approval'), // Approval counts.
  gate('scope', 'scope', 'scope_violation'), // Scope violation counts.
  gate('escalated', 'escalated', 'escalated'), // Escalation counts.
  gate('superseded-fail', 'superseded', 'failed'), gate('superseded-merge', 'superseded', 'merged', later), // Later merge clears failure.
  gate('pending-fail', 'pending', 'failed'), gate('pending-next', 'pending', 'pending', later), // Pending does not clear failure.
  gate('old-merge', 'old-merge', 'merged', earlier), gate('new-fail', 'old-merge', 'failed'), // Earlier merge does not clear failure.
  gate('alone', 'alone', 'failed'), // Failure without another gate counts.
  gate('orphan', 'missing-run', 'failed'), // Unattributed gates remain visible.
  gate('hidden-gate', 'hidden-run', 'awaiting_human_approval'), // Hidden gate returns when shown.
];
let includeHiddenCouncil = false;
let hiddenProjects = ['/scratch/repo'];
async function handle(route) {
  const path = new URL(route.request().url()).pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (route.request().headers().authorization !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/settings/hidden-projects') return json(hiddenProjects);
    if (path === '/api/sessions') return json(sessions);
    if (path === '/api/runs') return json(runs);
    if (path === '/api/councils') return json(includeHiddenCouncil ? [council, { ...council, id: 'c2', repo_cwd: '/scratch/repo' }] : [council]);
    if (path === '/api/pr-gates') return json(gates);
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: time });
    const one = runs.find(r => path === '/api/runs/' + r.id);
    if (one) return json({ run: one, commit: null, evidence: null });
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
  for (const [width, height] of [[1440, 900], [375, 812]]) {
    const page = await browser.newPage({ viewport: { width, height } });
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.route('**/*', handle);
    await page.addInitScript(() => { sessionStorage.setItem('pc-session', 'f'.repeat(32)); });
    for (const [hidden, counts] of [[true, [2, 1, 7]], [false, [3, 1, 8]]]) {
      hiddenProjects = hidden ? ['/scratch/repo'] : [];
      await page.goto('http://127.0.0.1:4310/?visit=1');
      await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected', null, { timeout: 5000 });
      const total = counts.reduce((a, b) => a + b, 0);
      await page.waitForFunction(expected => document.getElementById('needs-count')?.textContent === String(expected), total, { timeout: 5000 });
      assert.equal((await page.locator('#needs-count').textContent()).trim(), String(total));
      if (width === 375) await page.getByRole('button', { name: 'Workspace', exact: true }).click();
      await page.locator('#needs-you').click();
      for (const [index, view] of ['runs', 'council', 'pr_gates'].entries()) {
        assert.equal(await page.locator('[data-review-view="' + view + '"] .badge').textContent(), String(counts[index]));
      }
      if (width === 375) assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
    }
    includeHiddenCouncil = true;
    for (const [hidden, expected] of [[true, 10], [false, 13]]) {
      hiddenProjects = hidden ? ['/scratch/repo'] : [];
      await page.goto('http://127.0.0.1:4310/?visit=1');
      await page.waitForFunction(value => document.getElementById('needs-count')?.textContent === String(value), expected, { timeout: 5000 });
      if (width === 375) await page.getByRole('button', { name: 'Workspace', exact: true }).click();
      await page.locator('#needs-you').click();
      assert.equal(await page.locator('[data-review-view="council"] .badge').textContent(), hidden ? '1' : '2');
    }
    includeHiddenCouncil = false;
    assert.deepEqual(errors, []);
    await page.close();
  }
} finally { await browser.close(); }
console.log('attention-count ok');
