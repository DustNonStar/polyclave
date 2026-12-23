// Offline browser check of the PR gate kind: the card, the approval block, the
// picker and the Run review say whether a gate publishes one Run or merges a job
// branch, and the gate dialog sends `kind` only when a person picks one.
import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const origin = 'http://127.0.0.1:4310';
const at = '2026-12-23T00:00:00Z';
const shaB = 'b'.repeat(40);
const jobBranch = 'lead/s1-ui-gate-kind-with-a-long-job-branch-name';
const session = { id: 'sfixture', name: 'Fixture workspace', role: 'hub', repo_cwd: 'fixture', profile_id: 'builtin-hub', provider_model: 'default' };
const run = {
  id: 'r1', ticket_id: 't1', hub_session_id: 'sfixture', worker_session_id: 'w1', request_id: 'q1',
  repo_cwd: 'fixture', vendor: 'codex', model: null, instructions: 'do it', context_refs_json: null,
  base_branch: jobBranch, base_sha: 'c'.repeat(40), status: 'done', current_attempt: 1, max_attempts: 5,
  accepted_attempt_id: 1, detail: null, result_sha: shaB, observed_sha: shaB, result_source: 'agent',
  resolution: null, created_at: at, updated_at: at,
};
const makeGate = (id, kind, status) => ({
  id, run_id: 'r1', ticket_id: 't1', kind, job_branch: kind === 'job_branch' ? jobBranch : null, base_branch: 'main',
  repo_slug: 'org/repo', branch: kind === 'job_branch' ? jobBranch : 'polyclave/r1', base_sha: 'c'.repeat(40), head_sha: shaB,
  pr_number: 42, pr_url: 'https://github.com/org/repo/pull/42', status, status_detail: null, scope_violations: [],
  revise_rounds: 0, auto_merge_armed: false, review_mode: 'daily_heterogeneous', scm_policy: 'strict', merger_login: null,
  escalation_report: null, escalation_route: null, reviews: [], host_checks: [], approved_at: null, merged_sha: null, updated_at: at,
});
const defaults = {
  scm_policy: 'strict', merger_login: null, repo_slug: 'org/repo', branch: jobBranch, pr_title: 'Title',
  review_mode: 'daily_heterogeneous', reviewer: { vendor: 'claude', model: 'host-model', reasoning_effort: null },
};
let gates = [];
let posts = [];
let external = [];

async function handle(route) {
  const url = new URL(route.request().url());
  if (url.origin !== origin) { external.push(url.href); return route.abort(); }
  const path = url.pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (route.request().headers()['authorization'] !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/pr-gates') return json(gates);
    if (path.endsWith('/run') && path.startsWith('/api/pr-gates/') && route.request().method() === 'POST') {
      const body = JSON.parse(route.request().postData() ?? '{}');
      posts.push({ path, body });
      const started = makeGate('g_new', body.kind ?? 'job_branch', 'pending');
      gates = [started];
      return json(started);
    }
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/runs') return json([run]);
    if (path === '/api/runs/r1') return json({ run, commit: null, evidence: null });
    if (path === '/api/runs/r1/pr-gate-defaults') return json(defaults);
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: at });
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

async function openReview(width, height, lang) {
  const page = await browser.newPage({ viewport: { width, height } });
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.route('**/*', handle);
  await page.addInitScript(pref => {
    sessionStorage.setItem('pc-session', 'f'.repeat(32));
    localStorage.setItem('pc-lang', pref);
  }, lang);
  await page.goto(origin + '/?visit=1');
  await page.waitForFunction(() => document.getElementById('conn-dot')?.dataset.state === 'online', null, { timeout: 5000 });
  if (width === 375) await page.locator('.mobile-nav [data-pane="inspect"]').click();
  await page.locator('#tab-review').click();
  return { page, errors };
}
async function openGates(page) {
  await page.locator('[data-focus-key="rev-sub-pr_gates"]').click();
  await page.locator('.pr-gate-card').waitFor({ state: 'visible' });
}
async function noOverflow(page, selector, step) {
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), true, step + ': page overflow');
  const wide = await page.locator(selector).evaluate(el => [el, ...el.querySelectorAll('*')].filter(e =>
    // A text field scrolls its own long value; everything else must fit.
    !e.matches('input, select') && e.clientWidth > 0 && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== 'hidden'
  ).map(e => e.tagName + '.' + e.className));
  assert.deepEqual(wide, [], step + ': ' + selector + ' overflow');
}
/** Every badge under `selector` is on screen, untruncated, and says `label`. */
async function badges(page, selector, count, kind, label) {
  const found = page.locator(selector + ' .gate-kind');
  assert.equal(await found.count(), count);
  for (const badge of await found.all()) {
    assert.equal(await badge.isVisible(), true);
    assert.equal(await badge.getAttribute('data-gate-kind'), kind);
    assert.equal((await badge.innerText()).trim(), label);
    const fits = await badge.evaluate(el => {
      const box = el.getBoundingClientRect();
      return box.left >= 0 && box.right <= innerWidth && el.scrollWidth <= el.clientWidth + 1;
    });
    assert.equal(fits, true, label + ' badge is not cut off');
  }
}

try {
  for (const [width, height] of [[1440, 900], [375, 812]]) {
    const size = width + 'x' + height;
    for (const [lang, names] of [
      ['en', { per_run: 'Per run', job_branch: 'Job branch' }],
      ['zh-CN', { per_run: '单次 Run', job_branch: '任务分支' }],
    ]) {
      gates = [makeGate('g_job', 'job_branch', 'awaiting_human_approval'), makeGate('g_run', 'per_run', 'awaiting_human_approval')];
      external = [];
      const { page, errors } = await openReview(width, height, lang);
      await page.locator('[data-focus-key="view-pr-gate"]').waitFor({ state: 'visible' });
      await badges(page, '.card.decision', 1, 'job_branch', names.job_branch);
      await noOverflow(page, '.card.decision', 'run review');
      await openGates(page);
      for (const [id, kind] of [['g_run', 'per_run'], ['g_job', 'job_branch']]) {
        await page.locator('[data-focus-key="pr-gate-picker"]').selectOption(id);
        await page.locator('.pr-gate-card .chips [data-gate-kind="' + kind + '"]').waitFor({ state: 'visible' });
        await badges(page, '.pr-gate-card', 2, kind, names[kind]);
        await badges(page, '[data-approval="pending"]', 1, kind, names[kind]);
        assert.equal(await page.locator('[data-focus-key="approve-pr-gate"]').isVisible(), true);
        const option = await page.locator('[data-focus-key="pr-gate-picker"] option[value="' + id + '"]').textContent();
        assert.equal(option.endsWith(' · ' + names[kind]), true, option);
        await noOverflow(page, '.pr-gate-card', kind + ' card');
      }
      assert.deepEqual(external, [], 'no external request');
      assert.deepEqual(errors, []);
      console.log('gate kind badges ' + lang + ' ' + size + ' ok');
      await page.close();
    }

    // A gate from a host that sends no kind gets no badge rather than a guess.
    gates = [{ ...makeGate('g_old', 'per_run', 'awaiting_human_approval'), kind: undefined }];
    const old = await openReview(width, height, 'en');
    await openGates(old.page);
    assert.equal(await old.page.locator('.gate-kind').count(), 0);
    assert.deepEqual(old.errors, []);
    await old.page.close();

    for (const mode of ['open', 'rerun']) {
      for (const choice of ['auto', 'per_run', 'job_branch']) {
        gates = mode === 'rerun' ? [makeGate('g1', choice === 'auto' ? 'job_branch' : choice, 'paused')] : [];
        posts = [];
        external = [];
        const { page, errors } = await openReview(width, height, 'en');
        if (mode === 'rerun') await openGates(page);
        await page.locator('[data-focus-key="' + (mode === 'rerun' ? 'run-pr-gate' : 'open-pr-gate') + '"]').click();
        await page.locator('#dialog-title').waitFor({ state: 'visible' });
        const group = page.getByRole('radiogroup', { name: 'Gate kind' });
        const option = value => group.locator('[data-value="' + value + '"]');
        assert.equal(await option('auto').getAttribute('aria-checked'), 'true', 'Auto is the default');
        const branch = page.locator('.dlg-body input').nth(1);
        const suggested = await branch.inputValue();
        if (choice !== 'auto') await option(choice).click();
        assert.equal(await option(choice).getAttribute('aria-checked'), 'true');
        const expectedBranch = mode === 'open' && choice === 'per_run' ? 'polyclave/r1' : suggested;
        assert.equal(await branch.inputValue(), expectedBranch);
        const hint = await page.locator('[data-gate-kind-hint]').innerText();
        assert.match(hint, mode === 'rerun' ? /already “(Per run|Job branch)”/ : { auto: /^Auto:/, per_run: /^Per run:/, job_branch: /^Job branch:/ }[choice]);
        await noOverflow(page, '#modal', mode + ' ' + choice + ' dialog');

        await page.locator('.dlg-foot .btn-primary').click();
        await page.waitForFunction(() => !document.querySelector('dialog')?.open, null, { timeout: 5000 });
        assert.equal(posts.length, 1);
        assert.equal(posts[0].path, '/api/pr-gates/' + (mode === 'rerun' ? 'g1' : 'r1') + '/run');
        assert.equal(posts[0].body.branch, expectedBranch);
        assert.equal('kind' in posts[0].body, choice !== 'auto', 'Auto omits kind');
        if (choice !== 'auto') assert.equal(posts[0].body.kind, choice);
        assert.deepEqual(external, [], 'no external request');
        assert.deepEqual(errors, []);
        await page.close();
      }
      console.log('gate kind ' + mode + ' requests ' + size + ' ok');
    }

    // Leaving Per run restores the suggestion; a typed branch is never replaced.
    gates = [];
    const { page } = await openReview(width, height, 'en');
    await page.locator('[data-focus-key="open-pr-gate"]').click();
    await page.locator('#dialog-title').waitFor({ state: 'visible' });
    const group = page.getByRole('radiogroup', { name: 'Gate kind' });
    const branch = page.locator('.dlg-body input').nth(1);
    await group.locator('[data-value="per_run"]').click();
    await group.locator('[data-value="job_branch"]').click();
    assert.equal(await branch.inputValue(), jobBranch);
    await branch.fill('lead/typed');
    await group.locator('[data-value="per_run"]').click();
    assert.equal(await branch.inputValue(), 'lead/typed');
    await page.close();
  }
} finally {
  await browser.close();
}
