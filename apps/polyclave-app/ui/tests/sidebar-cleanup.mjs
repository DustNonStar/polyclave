import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';
const root = resolve('dist');
const paths = ['/work/polyclave', '/scratch/p0b3-bash/repo', '/scratch/p0b3-gh/repo', '/scratch/p0b4-free/repo'];
const labels = ['polyclave', 'p0b3-bash/repo', 'p0b3-gh/repo', 'p0b4-free/repo'];
const sessions = paths.map((repo_cwd, i) => ({ id: 's' + i, name: 'Hub ' + i, role: 'hub', repo_cwd, profile_id: 'builtin-hub', provider_model: 'default' }));
let hidden = []; let oldDaemon = false; const puts = []; const requests = [];
async function handle(route) {
  const url = new URL(route.request().url());
  const path = url.pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (route.request().headers()['authorization'] !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    requests.push([route.request().method(), path]);
    if (path === '/api/settings/hidden-projects') {
      if (oldDaemon && route.request().method() === 'GET') return json({}, 404);
      if (route.request().method() === 'PUT') {
        const body = route.request().postDataJSON(); puts.push(body);
        hidden = body.hidden ? [...hidden, body.repo_cwd] : hidden.filter(p => p !== body.repo_cwd);
      }
      return json(hidden);
    }
    if (path === '/api/sessions') return json(sessions);
    if (path === '/api/runs') return json([]);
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
    hidden = []; puts.length = 0; requests.length = 0;
    const page = await browser.newPage({ viewport: { width, height } });
    await page.route('**/*', handle);
    await page.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));
    await page.goto('http://127.0.0.1:4310/?visit=1');
    await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
    if (width === 375) await page.getByRole('button', { name: 'Workspace', exact: true }).click();
    await page.waitForFunction(() => document.getElementById('project-count')?.textContent === '4');
    assert.deepEqual(await page.locator('.project-head .name').allTextContents(), labels);
    assert.deepEqual(await page.locator('.project-head').evaluateAll(els => els.map(e => e.title)), paths);
    assert.equal(await page.locator('.project-head .name').evaluateAll(els => els.every(e => e.scrollWidth <= e.clientWidth)), true);
    await page.locator('.project-head').nth(1).click();
    await page.waitForFunction(
      expected => {
        const els = [...document.querySelectorAll('.project-body')];
        return els.length === expected.length && els.every((e, i) => (getComputedStyle(e).display === 'none') === expected[i]);
      },
      [false, true, false, false],
    );
    assert.deepEqual(await page.locator('.project-body').evaluateAll(els => els.map(e => getComputedStyle(e).display === 'none')), [false, true, false, false]);
    await page.locator('.project-head').nth(1).click();
    await page.waitForFunction(
      expected => {
        const els = [...document.querySelectorAll('.project-body')];
        return els.length === expected.length && els.every((e, i) => (getComputedStyle(e).display === 'none') === expected[i]);
      },
      [false, false, false, false],
    );
    assert.deepEqual(await page.locator('.project-body').evaluateAll(els => els.map(e => getComputedStyle(e).display === 'none')), [false, false, false, false]);
    await page.locator('.project-hide[data-repo="/scratch/p0b3-gh/repo"]').click();
    await page.waitForFunction(() => document.getElementById('project-count')?.textContent === '3');
    assert.deepEqual(puts[0], { repo_cwd: paths[2], hidden: true });
    assert.equal(await page.locator('.project-head[title="/scratch/p0b3-gh/repo"]').count(), 0);
    assert.equal(requests.filter(([method, path]) => path === '/api/sessions' && method !== 'GET').length, 0);
    assert.equal(requests.filter(([method]) => method === 'DELETE').length, 0);
    if (width === 1440) {
      await page.locator('#usage').click();
      const row = page.locator('#set-projects .project-setting[data-repo="/scratch/p0b3-gh/repo"]');
      assert.match(await row.textContent(), /\/scratch\/p0b3-gh\/repo/);
      await row.locator('[data-project-toggle]').click();
      await page.waitForFunction(() => document.getElementById('project-count')?.textContent === '4');
      assert.deepEqual(puts[1], { repo_cwd: paths[2], hidden: false });
    }
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
    await page.close();
  }
  hidden = ['/orphan/repo'];
  const extra = await browser.newPage();
  await extra.route('**/*', handle);
  await extra.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));
  await extra.goto('http://127.0.0.1:4310/?visit=1');
  await extra.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
  await extra.locator('#usage').click();
  const orphan = extra.locator('#set-projects .project-setting[data-repo="/orphan/repo"]');
  assert.match(await orphan.textContent(), /orphan\/repo/);
  await orphan.locator('[data-project-toggle]').click();
  await extra.waitForFunction(() => !document.querySelector('#set-projects .project-setting[data-repo="/orphan/repo"]'));
  await extra.close();

  const original = sessions.map(s => s.repo_cwd);
  const collision = ['/alpha/shared/repo', '/beta/shared/repo', '\\gamma\\shared\\repo', '/work/polyclave'];
  sessions.forEach((s, i) => { s.repo_cwd = collision[i]; });
  hidden = []; oldDaemon = true;
  const legacy = await browser.newPage();
  await legacy.route('**/*', handle);
  await legacy.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));
  await legacy.goto('http://127.0.0.1:4310/?visit=1');
  await legacy.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
  await legacy.waitForFunction(() => document.getElementById('project-count')?.textContent === '4');
  assert.equal(await legacy.locator('.project-head').count(), 4);
  assert.deepEqual(await legacy.locator('.project-head .name').allTextContents(), ['alpha/shared/repo', 'beta/shared/repo', 'gamma/shared/repo', 'polyclave']);
  sessions.forEach((s, i) => { s.repo_cwd = original[i]; });
  await legacy.close();
  console.log('sidebar-cleanup ok');
} finally { await browser.close(); }
