// Offline checks for host defaults and the PR gate submission at desktop and phone widths.
import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const session = { id: 'sfixture', name: 'Fixture workspace', role: 'hub', repo_cwd: 'fixture', profile_id: 'builtin-hub', provider_model: 'default' };
const run = { id: 'r1', ticket_id: 't1', hub_session_id: 'sfixture', worker_session_id: 'w1', request_id: 'q1', repo_cwd: 'fixture', vendor: 'codex', model: null, instructions: 'Original instruction', context_refs_json: null, base_branch: 'main', base_sha: 'c'.repeat(40), status: 'done', current_attempt: 1, max_attempts: 5, accepted_attempt_id: 1, detail: null, result_sha: 'b'.repeat(40), observed_sha: 'b'.repeat(40), result_source: 'agent', resolution: null, created_at: '2026-11-28T00:00:00Z', updated_at: '2026-11-28T00:00:00Z' };
const run2 = { ...run, id: 'r2', instructions: 'Second instruction' };
let twoRuns = false;
const baseDefaults = { scm_policy: 'strict', repo_slug: 'org/repo', branch: 'feature/from-host', pr_title: 'Title from host', review_mode: 'daily_heterogeneous', reviewer: { vendor: 'claude', model: 'host-model', reasoning_effort: 'high' } };
let defaults = baseDefaults;
let posts = [];
let defaultsRequests = 0;
let delayDefaults = null;

async function handle(route) {
  const path = new URL(route.request().url()).pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (route.request().headers()['authorization'] !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/runs') return json(twoRuns ? [run, run2] : [run]);
    if (path === '/api/runs/r1') return json({ run, commit: null, evidence: null });
    if (path === '/api/runs/r2') return json({ run: run2, commit: null, evidence: null });
    if (path === '/api/runs/r1/pr-gate-defaults' || path === '/api/runs/r2/pr-gate-defaults') {
      defaultsRequests++;
      if (delayDefaults) await delayDefaults(defaultsRequests);
      return defaults === null ? json({}, 500) : json(defaults);
    }
    if (path === '/api/pr-gates/r1/run' && route.request().method() === 'POST') {
      posts.push(JSON.parse(route.request().postData() ?? '{}'));
      return json({ id: 'g1' });
    }
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: '' });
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
    for (const variant of ['strict', 'local', 'missing', 'failure']) {
      defaults = variant === 'failure' ? null : { ...baseDefaults, ...(variant === 'local' ? { scm_policy: 'local_only', repo_slug: 'local/fixture' } : variant === 'missing' ? { repo_slug: null } : {}) };
      posts = [];
      defaultsRequests = 0;
      const page = await browser.newPage({ viewport: { width, height } });
      const errors = [];
      page.on('pageerror', e => errors.push(e.message));
      await page.route('**/*', handle);
      await page.addInitScript(() => { sessionStorage.setItem('pc-session', 'f'.repeat(32)); });
      await page.goto('http://127.0.0.1:4310/?visit=1');
      await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
      if (width === 375) await page.getByRole('button', { name: 'Inspect', exact: true }).click();
      await page.locator('#tab-review').click();
      await page.locator('[data-focus-key="open-pr-gate"]').click();
      const dialog = page.locator('#modal');
      await page.locator('#dialog-title').waitFor({ state: 'visible' });
      const fields = dialog.locator('.dlg-body input');
      const slug = fields.nth(0);
      assert.equal(await slug.inputValue(), variant === 'local' ? 'local/fixture' : variant === 'strict' ? 'org/repo' : '');
      assert.equal(await slug.evaluate(el => el.readOnly), variant === 'local');
      if (variant !== 'failure') {
        assert.equal(await fields.nth(1).inputValue(), baseDefaults.branch);
        assert.equal(await fields.nth(2).inputValue(), baseDefaults.pr_title);
        assert.equal(await fields.nth(3).inputValue(), baseDefaults.reviewer.model);
        assert.equal(await dialog.getByRole('radio', { name: 'Daily' }).getAttribute('aria-checked'), 'true');
        assert.equal(await dialog.getByRole('radio', { name: 'Claude' }).getAttribute('aria-checked'), 'true');
        assert.equal(await dialog.getByRole('radio', { name: 'High', exact: true }).getAttribute('aria-checked'), 'true');
      } else {
        assert.equal(await fields.nth(1).inputValue(), 'polyclave/r1');
        assert.equal(await fields.nth(2).inputValue(), 'Original instruction');
      }
      const overflow = await dialog.evaluate(el => [...el.querySelectorAll('*'), el].filter(e => e.scrollWidth > e.clientWidth && getComputedStyle(e).overflowX === 'visible').map(e => e.tagName));
      assert.deepEqual(overflow, [], 'dialog has no visible horizontal overflow');
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      if (variant === 'missing') assert.match(await dialog.innerText(), /No GitHub origin found/);
      await dialog.locator('.dlg-foot').getByRole('button', { name: 'Open PR Gate' }).click();
      if (variant === 'missing' || variant === 'failure') {
        assert.match(await dialog.innerText(), /Enter repository as owner\/repo/);
        assert.equal(posts.length, 0);
      } else {
        await page.waitForFunction(() => !document.querySelector('dialog')?.open);
        assert.deepEqual(posts, [{ ...(variant === 'strict' ? { repo_slug: 'org/repo' } : {}), branch: baseDefaults.branch, pr_title: baseDefaults.pr_title, review_mode: baseDefaults.review_mode, hub_session_id: 'sfixture', reviewers: [{ vendor: 'claude', model: 'host-model', reasoning_effort: 'high' }] }]);
      }
      assert.deepEqual(errors, []);
      await page.close();
    }
    defaults = baseDefaults;
    defaultsRequests = 0;
    let releaseFirst, releaseLater, requestStarted;
    const first = new Promise(resolve => { releaseFirst = resolve; });
    const later = new Promise(resolve => { releaseLater = resolve; });
    const started = new Promise(resolve => { requestStarted = resolve; });
    delayDefaults = count => { requestStarted(); return count === 1 ? first : later; };
    const page = await browser.newPage({ viewport: { width, height } });
    await page.route('**/*', handle);
    await page.addInitScript(() => { sessionStorage.setItem('pc-session', 'f'.repeat(32)); });
    await page.goto('http://127.0.0.1:4310/?visit=1');
    await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
    if (width === 375) await page.getByRole('button', { name: 'Inspect', exact: true }).click();
    await page.locator('#tab-review').click();
    await page.locator('[data-focus-key="open-pr-gate"]').evaluate(button => { button.click(); button.click(); });
    await started;
    releaseFirst();
    const dialog = page.locator('#modal');
    await page.locator('#dialog-title').waitFor({ state: 'visible' });
    const slug = dialog.locator('.dlg-body input').nth(0);
    await slug.fill('typed/repo');
    const laterResponse = defaultsRequests > 1 ? page.waitForResponse(response => response.url().endsWith('/pr-gate-defaults')) : null;
    releaseLater();
    if (laterResponse) await laterResponse;
    assert.equal(defaultsRequests, 1);
    assert.equal(await page.locator('dialog[open]').count(), 1);
    assert.equal(await slug.inputValue(), 'typed/repo');
    delayDefaults = null;
    await page.close();
    twoRuns = true;
    defaultsRequests = 0;
    let releasePending, firstStarted, secondStarted;
    const pending = new Promise(resolve => { releasePending = resolve; });
    const firstRequest = new Promise(resolve => { firstStarted = resolve; });
    const secondRequest = new Promise(resolve => { secondStarted = resolve; });
    delayDefaults = count => { if (count === 1) { firstStarted(); return pending; } secondStarted(); };
    const secondPage = await browser.newPage({ viewport: { width, height } });
    await secondPage.route('**/*', handle);
    await secondPage.addInitScript(() => { sessionStorage.setItem('pc-session', 'f'.repeat(32)); });
    await secondPage.goto('http://127.0.0.1:4310/?visit=1');
    await secondPage.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
    if (width === 375) await secondPage.getByRole('button', { name: 'Workspace', exact: true }).click();
    await secondPage.locator('[data-focus-key="run:r1"]').click();
    if (width === 375) await secondPage.getByRole('button', { name: 'Inspect', exact: true }).click();
    await secondPage.locator('#tab-review').click();
    await secondPage.locator('[data-focus-key="open-pr-gate"]').click();
    await firstRequest;
    if (width === 375) await secondPage.getByRole('button', { name: 'Workspace', exact: true }).click();
    await secondPage.locator('[data-focus-key="run:r2"]').click();
    if (width === 375) await secondPage.getByRole('button', { name: 'Inspect', exact: true }).click();
    await secondPage.locator('#tab-review').click();
    await secondPage.locator('[data-focus-key="open-pr-gate"]').click();
    await secondRequest;
    await secondPage.locator('#dialog-title').waitFor({ state: 'visible' });
    const staleResponse = secondPage.waitForResponse(response => response.url().includes('/r1/pr-gate-defaults'));
    releasePending();
    await staleResponse;
    assert.equal(await secondPage.locator('dialog[open]').count(), 1);
    assert.equal(defaultsRequests, 2);
    await secondPage.close();
    delayDefaults = null;
    twoRuns = false;
    console.log('PR gate defaults ' + width + 'x' + height + ' ok');
  }
} finally {
  await browser.close();
}
