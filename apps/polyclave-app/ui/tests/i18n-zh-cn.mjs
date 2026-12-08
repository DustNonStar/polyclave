// Offline language and mobile overflow checks using the approval-card fixture.
import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const session = { id: 'sfixture', name: 'Fixture workspace', role: 'hub', repo_cwd: 'fixture', profile_id: 'builtin-hub', provider_model: 'default' };
const sha = 'b'.repeat(40);
const run = {
  id: 'r1', ticket_id: 't1', hub_session_id: 'sfixture', worker_session_id: 'w1', request_id: 'q1',
  repo_cwd: 'fixture', vendor: 'codex', model: 'gpt-5.5', instructions: 'Normalise Windows paths', context_refs_json: null,
  base_branch: 'main', base_sha: '1'.repeat(40), status: 'needs_review', current_attempt: 2, max_attempts: 3,
  accepted_attempt_id: null, detail: 'mirror tip differs from the receipt', result_sha: null, observed_sha: sha,
  result_source: null, resolution: null, created_at: '2026-11-27T00:00:00Z', updated_at: '2026-11-27T00:05:00Z',
};
const detail = {
  run, commit: { commits: 'bbbbbbbbbbbb fix(config): normalise paths', files: '14\t3\tcrates/config/src/load.rs' },
  evidence: { attempt_no: 2, receipt_sha: 'a'.repeat(40), worker_claim: 'Changed the loader and added a test.', test_sha: sha, receipt_tests: null, receipt_tests_status: null, receipt_not_done: null, test_results: [] },
};

async function handle(route) {
  const path = new URL(route.request().url()).pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (route.request().headers().authorization !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/runs') return json([run]);
    if (path === '/api/runs/r1') return json(detail);
    if (path === '/api/profiles') return json([{ id: 'builtin-hub', kind: 'codex_cli', display_name: 'Codex CLI', models: ['default'] }]);
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: '2026-11-27T00:00:00Z' });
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
async function openPage(width, height, locale, preference) {
  const context = await browser.newContext({ viewport: { width, height }, locale });
  await context.route('**/*', handle);
  await context.addInitScript(pref => {
    sessionStorage.setItem('pc-session', 'f'.repeat(32));
    if (pref !== null) localStorage.setItem('pc-lang', pref);
  }, preference);
  const page = await context.newPage();
  await page.goto('http://127.0.0.1:4310/');
  await page.waitForFunction(() => document.getElementById('conn-dot')?.dataset.state === 'online', null, { timeout: 5000 });
  return { context, page };
}
async function noOverflow(page, selector) {
  const wide = await page.locator(selector).evaluate(root => [root, ...root.querySelectorAll('*')].filter(el =>
    el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).overflowX === 'visible'
  ).map(el => el.tagName + (el.className ? '.' + String(el.className) : '')));
  assert.deepEqual(wide, [], selector + ' visible overflow');
}
try {
  for (const [width, height] of [[1440, 900], [375, 812]]) {
    const viewport = width + 'x' + height;
    const { context, page } = await openPage(width, height, 'en-US', null);
    assert.equal(await page.locator('html').getAttribute('lang'), 'en');
    assert.equal((await page.locator('#pause-toggle').innerText()).trim(), 'Pause');
    console.log('default language ' + viewport + ' ok');
    if (width === 375) await page.locator('.mobile-nav [data-pane="work"]').click();
    await page.locator('#usage').click();
    await page.locator('#set-language').getByRole('radio', { name: '简体中文' }).click();
    assert.equal(await page.locator('html').getAttribute('lang'), 'zh-CN');
    assert.equal((await page.locator('#pause-toggle').innerText()).trim(), '暂停');
    assert.match(await page.locator('#modal').innerText(), /语言/);
    assert.equal(await page.evaluate(() => localStorage.getItem('pc-lang')), 'zh-CN');
    if (width === 375) {
      for (const selector of ['.statusbar', '.mobile-nav', '#modal']) await noOverflow(page, selector);
    }
    await page.reload();
    await page.waitForFunction(() => document.documentElement.lang === 'zh-CN' && document.getElementById('conn-dot')?.dataset.state === 'online', null, { timeout: 5000 });
    assert.equal((await page.locator('#pause-toggle').innerText()).trim(), '暂停');
    console.log('language switch and persistence ' + viewport + ' ok');
    if (width === 375) await page.locator('.mobile-nav [data-pane="work"]').click();
    await page.locator('[data-focus-key="sess:sfixture"]').click();
    if (width === 375) await page.locator('.mobile-nav [data-pane="inspect"]').click();
    await page.locator('#inspect .run-card .pill-tag').waitFor({ state: 'visible' });
    assert.match((await page.locator('#inspect .run-card .pill-tag').innerText()).trim(), /^待评审/);
    if (width === 375) await page.locator('.mobile-nav [data-pane="work"]').click();
    await page.locator('#needs-you').click();
    await page.locator('.evidence').waitFor({ state: 'visible' });
    assert.match(await page.locator('.evidence').innerText(), /交付已验证/);
    assert.match(await page.locator('#inspect-tabs').innerText(), /评审/);
    assert.equal((await page.locator('.review-head .pill-tag').innerText()).trim(), '待评审');
    if (width === 375) {
      for (const selector of ['.evidence', '.inspector', '.card.decision']) await noOverflow(page, selector);
      console.log('mobile overflow ' + viewport + ' ok');
    }
    await context.close();
    const noPreference = await openPage(width, height, 'zh-CN', null);
    assert.equal(await noPreference.page.locator('html').getAttribute('lang'), 'en');
    assert.equal((await noPreference.page.locator('#pause-toggle').innerText()).trim(), 'Pause');
    await noPreference.context.close();
    for (const [locale, expected] of [['zh-CN', 'zh-CN'], ['en-US', 'en']]) {
      const auto = await openPage(width, height, locale, 'auto');
      assert.equal(await auto.page.locator('html').getAttribute('lang'), expected);
      console.log('auto ' + locale + ' ' + viewport + ' ok');
      await auto.context.close();
    }
  }
} finally {
  await browser.close();
}
