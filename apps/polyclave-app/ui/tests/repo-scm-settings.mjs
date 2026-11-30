import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const session = { id: 'sfixture', name: 'Fixture', role: 'hub', repo_cwd: 'fixture', profile_id: 'builtin-hub', provider_model: 'default' };
const gate = { id: 'g1', run_id: 'r1', ticket_id: 't1', repo_slug: 'org/repo', branch: 'feature', base_sha: 'c'.repeat(40), head_sha: 'b'.repeat(40), pr_number: 42, pr_url: 'https://github.com/org/repo/pull/42', status: 'awaiting_merger', merger_login: 'alice', touched_paths: [], scope_violations: [], revise_rounds: 0, auto_merge_armed: false, updated_at: '', reviews: [] };
let settings, reviewer, puts, applies;
async function handle(route) {
  const path = new URL(route.request().url()).pathname;
  const json = body => route.fulfill({ contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (path === '/api/events') return route.fulfill({ contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/settings/scm-accounts') return json({ reviewer_account: reviewer });
    if (path === '/api/settings/repo-scm') {
      if (route.request().method() === 'PUT') {
        const body = JSON.parse(route.request().postData());
        puts.push(body);
        settings = settings.filter(s => s.repo_slug !== body.repo_slug);
        if (body.protected_mode) settings.push({ ...body, updated_at: '' });
        return json({ ...body, updated_at: '' });
      }
      return json(settings);
    }
    if (path === '/api/settings/repo-scm/apply-protection') { applies.push(JSON.parse(route.request().postData())); return json({ required_approving_review_count: 1 }); }
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/pr-gates') return json([gate]);
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: '' });
    if (path === '/api/settings/review-policy') return json({ mode: 'daily_heterogeneous', blind_seats: [], max_revise_rounds: 3, updated_at: '' });
    return json([]);
  }
  const file = path === '/' ? 'index.html' : path.slice(1), exact = resolve(root, file);
  if (!exact.startsWith(root + sep)) return route.fulfill({ status: 403, body: '' });
  return route.fulfill({ body: await readFile(exact), contentType: file.endsWith('.css') ? 'text/css' : file.endsWith('.js') ? 'text/javascript' : 'text/html' });
}
const { POLYCLAVE_CHROMIUM, POLYCLAVE_BROWSER_CHANNEL } = process.env;
const browser = await chromium.launch(POLYCLAVE_CHROMIUM ? { executablePath: POLYCLAVE_CHROMIUM } : POLYCLAVE_BROWSER_CHANNEL === 'chrome' ? { channel: 'chrome' } : {});
try {
  for (const [width, height] of [[1440, 900], [375, 812]]) {
    for (const available of [false, true]) {
      settings = []; reviewer = available; puts = []; applies = [];
      const page = await browser.newPage({ viewport: { width, height } });
      await page.route('**/*', handle);
      await page.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));
      await page.goto('http://127.0.0.1:4310/?visit=1');
      await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
      if (width === 375) await page.getByRole('button', { name: 'Workspace', exact: true }).click();
      await page.getByRole('button', { name: /Settings/ }).first().click();
      const section = page.locator('#set-repo-merge');
      await section.getByLabel('GitHub repository (owner/repo)').fill('org/repo');
      await section.getByLabel('Protected branch').check();
      assert.equal(await section.getByRole('button', { name: 'Save', exact: true }).isDisabled(), true);
      assert.equal(await section.locator('option[value="second_account"]').isDisabled(), !available);
      await section.getByLabel('Merge mode').selectOption(available ? 'second_account' : 'designated_merger');
      if (!available) await section.getByLabel('Designated merger login').fill('alice');
      const saved = page.waitForResponse(r => r.url().endsWith('/api/settings/repo-scm') && r.request().method() === 'PUT');
      await section.getByRole('button', { name: 'Save', exact: true }).click();
      await saved;
      assert.deepEqual(puts[0], { repo_slug: 'org/repo', protected_mode: available ? 'second_account' : 'designated_merger', merger_login: available ? null : 'alice' });
      await section.locator('.card').first().getByLabel('GitHub repository (owner/repo)').waitFor();
      await page.waitForFunction(() => document.querySelector('#set-repo-merge input[readonly]'));
      const card = section.locator('.card').first();
      await card.getByRole('button', { name: 'Also turn on protection on GitHub' }).waitFor({ state: 'visible' });
      page.once('dialog', async d => { assert.match(d.message(), /org\/repo.*main/); await d.dismiss(); });
      await card.getByRole('button', { name: 'Also turn on protection on GitHub' }).click();
      assert.equal(applies.length, 0);
      page.once('dialog', d => d.accept());
      const applied = page.waitForResponse(r => r.url().endsWith('/apply-protection'));
      await card.getByRole('button', { name: 'Also turn on protection on GitHub' }).click();
      await applied;
      assert.deepEqual(applies[0], { repo_slug: 'org/repo', base_branch: 'main', confirm: true });
      assert.deepEqual(await section.evaluate(el => [...el.querySelectorAll('*')].filter(e => e.scrollWidth > e.clientWidth && getComputedStyle(e).overflowX === 'visible').map(e => e.tagName)), []);
      await card.getByLabel('Protected branch').uncheck();
      const removed = page.waitForResponse(r => r.url().endsWith('/api/settings/repo-scm') && r.request().method() === 'PUT');
      await card.getByRole('button', { name: 'Save', exact: true }).click();
      await removed;
      assert.deepEqual(puts[1], { repo_slug: 'org/repo', protected_mode: null, merger_login: null });
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      await page.locator('#modal').evaluate(d => d.close());
      if (width === 375) await page.getByRole('button', { name: 'Inspect', exact: true }).click();
      await page.locator('#tab-review').click();
      await page.locator('[data-focus-key="rev-sub-pr_gates"]').click();
      assert.match(await page.locator('.pr-gate-card').innerText(), /Waiting for alice to merge on GitHub/);
      assert.equal(await page.locator('.pr-gate-card [data-pr-link]').count(), 1);
      assert.equal(await page.locator('[data-focus-key="approve-pr-gate"]').count(), 0);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      await page.close();
    }
  }
} finally { await browser.close(); }
