import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const session = { id: 'sfixture', name: 'Fixture', role: 'hub', repo_cwd: 'fixture', profile_id: 'builtin-hub', provider_model: 'default' };
const gate = { id: 'g1', run_id: 'r1', ticket_id: 't1', repo_slug: 'org/repo', branch: 'feature', base_sha: 'c'.repeat(40), head_sha: 'b'.repeat(40), pr_number: 42, pr_url: 'https://github.com/org/repo/pull/42', status: 'awaiting_merger', scm_policy: 'designated_merger', merger_login: 'alice', touched_paths: [], scope_violations: [], revise_rounds: 0, auto_merge_armed: false, updated_at: '', reviews: [] };
const run = { id: 'r1', hub_session_id: 'sfixture', vendor: 'codex', instructions: 'Test', result_sha: 'b'.repeat(40), status: 'done' };
let settings, reviewer, puts, applies, failSave, failAccounts, failSettings, failReload;
async function handle(route) {
  const path = new URL(route.request().url()).pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (path === '/api/events') return route.fulfill({ contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/settings/scm-accounts') return failAccounts ? json({ message: 'accounts unavailable' }, 500) : json({ reviewer_account: reviewer });
    if (path === '/api/settings/repo-scm') {
      if (route.request().method() === 'PUT') {
        if (failSave) return json({ message: 'Add the missing reviewer account.' }, 400);
        const body = JSON.parse(route.request().postData());
        puts.push(body);
        settings = settings.filter(s => s.repo_slug !== body.repo_slug);
        if (body.protected_mode) settings.push({ ...body, updated_at: '' });
        return json({ ...body, updated_at: '' });
      }
      return failSettings || (failReload && puts.length) ? json({ message: 'settings unavailable' }, 500) : json(settings);
    }
    if (path === '/api/settings/repo-scm/apply-protection') { applies.push(JSON.parse(route.request().postData())); return json({ required_approving_review_count: 1 }); }
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/runs/r1') return json({ run, commit: null, evidence: null });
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
      settings = []; reviewer = available; puts = []; applies = []; failSave = false; failAccounts = false; failSettings = false; failReload = false;
      const page = await browser.newPage({ viewport: { width, height } });
      await page.route('**/*', handle);
      await page.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));
      await page.goto('http://127.0.0.1:4310/?visit=1');
      await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
      if (width === 375) await page.getByRole('button', { name: 'Workspace', exact: true }).click();
      await page.getByRole('button', { name: /Settings/ }).first().click();
      const section = page.locator('#set-repo-merge');
      await section.getByLabel('GitHub repository (owner/repo)').fill('org/repo');
      assert.equal(await section.getByLabel('Automatic merge mode').inputValue(), 'human');
      assert.equal(await section.getByLabel('Extra sensitive paths').count(), 1);
      assert.equal(await section.getByRole('button', { name: 'Save', exact: true }).isDisabled(), false);
      await section.getByLabel('Protected branch').check();
      if (!available) assert.equal(await section.getByText('add a reviewer account first').isVisible(), true);
      assert.equal(await section.getByRole('button', { name: 'Save', exact: true }).isDisabled(), true);
      assert.equal(await section.locator('option[value="second_account"]').isDisabled(), !available);
      await section.getByLabel('Merge mode', { exact: true }).selectOption(available ? 'second_account' : 'designated_merger');
      if (!available) await section.getByLabel('Designated merger login').fill('alice');
      assert.equal(await section.getByLabel('Automatic merge mode').isDisabled(), !available);
      if (!available) await section.getByText('The designated merger always merges on GitHub').waitFor();
      if (available) await section.getByLabel('Automatic merge mode').selectOption('by_risk');
      await section.getByLabel('Extra sensitive paths').fill('private/, secrets/');
      failSave = true;
      await section.getByRole('button', { name: 'Save', exact: true }).click();
      await section.getByText(/Add the missing reviewer account/).waitFor();
      failSave = false;
      const saved = page.waitForResponse(r => r.url().endsWith('/api/settings/repo-scm') && r.request().method() === 'PUT');
      await section.getByRole('button', { name: 'Save', exact: true }).click();
      await saved;
      assert.deepEqual(puts[0], { repo_slug: 'org/repo', protected_mode: available ? 'second_account' : 'designated_merger', merger_login: available ? null : 'alice', merge_mode: available ? 'by_risk' : 'human', extra_sensitive_paths: ['private/', 'secrets/'] });
      await section.locator('.card').first().getByLabel('GitHub repository (owner/repo)').waitFor();
      await page.waitForFunction(() => document.querySelector('#set-repo-merge input[readonly]'));
      const card = section.locator('.card').first();
      await card.getByRole('button', { name: 'Also turn on protection on GitHub' }).waitFor({ state: 'visible' });
      await card.getByRole('button', { name: 'Also turn on protection on GitHub' }).click();
      const confirmation = card.getByRole('group', { name: /org\/repo.*main/ });
      await confirmation.getByRole('button', { name: 'Cancel' }).click();
      assert.equal(applies.length, 0);
      await card.getByRole('button', { name: 'Also turn on protection on GitHub' }).click();
      await confirmation.getByRole('button', { name: 'Confirm' }).press('Escape');
      assert.equal(applies.length, 0);
      await card.getByRole('button', { name: 'Also turn on protection on GitHub' }).click();
      const applied = page.waitForResponse(r => r.url().endsWith('/apply-protection'));
      await confirmation.getByRole('button', { name: 'Confirm' }).click();
      await applied;
      await card.getByText('Required approving reviews: 1').waitFor();
      assert.deepEqual(applies[0], { repo_slug: 'org/repo', base_branch: 'main', confirm: true });
      assert.deepEqual(await section.evaluate(el => [...el.querySelectorAll('*')].filter(e => e.scrollWidth > e.clientWidth && getComputedStyle(e).overflowX === 'visible').map(e => e.tagName)), []);
      if (available) {
        await card.getByLabel('Automatic merge mode').selectOption('direct');
        const oldCard = await card.elementHandle();
        const directSaved = page.waitForResponse(r => r.url().endsWith('/api/settings/repo-scm') && r.request().method() === 'PUT');
        await card.getByRole('button', { name: 'Save', exact: true }).click();
        await directSaved;
        assert.equal(puts[1].merge_mode, 'direct');
        await oldCard.waitForElementState('hidden');
        await card.getByLabel('Automatic merge mode').waitFor();
      }
      await card.getByLabel('Protected branch').uncheck();
      const removed = page.waitForResponse(r => r.url().endsWith('/api/settings/repo-scm') && r.request().method() === 'PUT');
      await card.getByRole('button', { name: 'Save', exact: true }).click();
      await removed;
      assert.deepEqual(puts[available ? 2 : 1], { repo_slug: 'org/repo', protected_mode: null, merger_login: null, merge_mode: available ? 'direct' : 'human', extra_sensitive_paths: ['private/', 'secrets/'] });
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      await page.locator('#modal').evaluate(d => d.close());
      if (width === 375) await page.getByRole('button', { name: 'Inspect', exact: true }).click();
      await page.locator('#tab-review').click();
      await page.locator('[data-focus-key="rev-sub-pr_gates"]').click();
      assert.match(await page.locator('.pr-gate-card').innerText(), /Waiting for alice to merge on GitHub/);
      assert.equal(await page.locator('.pr-gate-card [data-pr-link]').count(), 1);
      assert.equal(await page.locator('[data-focus-key="approve-pr-gate"]').count(), 0);
      gate.status = 'awaiting_checks'; gate.status_detail = 'Checks are pending';
      await page.reload();
      await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
      if (width === 375) await page.getByRole('button', { name: 'Inspect', exact: true }).click();
      await page.locator('#tab-review').click();
      await page.locator('[data-focus-key="rev-sub-pr_gates"]').click();
      await page.getByText('Waiting for checks, then merging automatically').waitFor();
      await page.getByText('Checks are pending').waitFor();
      gate.status = 'failed';
      await page.reload();
      await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
      if (width === 375) await page.getByRole('button', { name: 'Inspect', exact: true }).click();
      await page.locator('#tab-review').click();
      await page.locator('[data-focus-key="rev-sub-pr_gates"]').click();
      await page.locator('[data-focus-key="run-pr-gate"]').click();
      await page.locator('#dialog-title').waitFor({ state: 'visible' });
      assert.match(await page.locator('#modal').innerText(), /Merge: designated merger alice/);
      await page.locator('#modal').getByRole('button', { name: 'Cancel' }).click();
      gate.scm_policy = 'local_only';
      await page.reload();
      await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
      if (width === 375) await page.getByRole('button', { name: 'Inspect', exact: true }).click();
      await page.locator('#tab-review').click();
      await page.locator('[data-focus-key="rev-sub-pr_gates"]').click();
      await page.locator('[data-focus-key="run-pr-gate"]').click();
      await page.locator('#dialog-title').waitFor({ state: 'visible' });
      assert.match(await page.locator('#modal').innerText(), /Merge: local result branch only/);
      await page.locator('#modal').getByRole('button', { name: 'Cancel' }).click();
      assert.equal(await page.locator('.pr-gate-card [data-pr-link]').count(), 1);
      assert.equal(await page.locator('[data-focus-key="approve-pr-gate"]').count(), 0);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      await page.close();
      gate.scm_policy = 'designated_merger';
      gate.status = 'awaiting_merger';
      gate.status_detail = null;
    }
    for (const failure of ['accounts', 'settings', 'reload']) {
      settings = []; reviewer = false; puts = []; applies = []; failSave = false;
      failAccounts = failure === 'accounts'; failSettings = failure === 'settings'; failReload = failure === 'reload';
      const page = await browser.newPage({ viewport: { width, height } });
      await page.route('**/*', handle);
      await page.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));
      await page.goto('http://127.0.0.1:4310/?visit=1');
      await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
      if (width === 375) await page.getByRole('button', { name: 'Workspace', exact: true }).click();
      await page.getByRole('button', { name: /Settings/ }).first().click();
      const section = page.locator('#set-repo-merge');
      await section.getByLabel('GitHub repository (owner/repo)').fill('org/repo');
      if (failAccounts) {
        await section.getByLabel('Protected branch').check();
        await section.getByText('Could not read the reviewer account').waitFor();
        assert.equal(await section.locator('option[value="second_account"]').isDisabled(), false);
        assert.equal(await section.getByText('add a reviewer account first').count(), 0);
        await section.getByLabel('Merge mode', { exact: true }).selectOption('second_account');
      }
      await section.getByRole('button', { name: 'Save', exact: true }).click();
      if (failSettings) {
        assert.equal(puts.length, 0);
        await section.getByRole('group', { name: /may overwrite an existing setting/ }).getByRole('button', { name: 'Confirm' }).click();
      }
      if (failSettings || failReload) await section.getByText('Saved; reload to refresh').waitFor();
      else await page.waitForFunction(() => document.querySelector('#set-repo-merge input[readonly]'));
      assert.equal(puts.length, 1);
      await page.close();
    }
    console.log('repo-scm settings ' + width + 'x' + height + ' ok');
  }
} finally { await browser.close(); }
