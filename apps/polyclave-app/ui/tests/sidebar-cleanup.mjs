import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';
const root = resolve('dist');
const paths = ['/work/polyclave', '/scratch/p0b3-bash/repo', '/scratch/p0b3-gh/repo', '/scratch/p0b4-free/repo'];
const labels = ['polyclave', 'p0b3-bash/repo', 'p0b3-gh/repo', 'p0b4-free/repo'];
const sessions = paths.map((repo_cwd, i) => ({ id: 's' + i, name: 'Hub ' + i, role: 'hub', repo_cwd, profile_id: 'builtin-hub', provider_model: 'default' }));
let hidden = []; const puts = []; const requests = [];
async function handle(route) {
  const url = new URL(route.request().url());
  const path = url.pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
  if (path.startsWith('/api/')) {
    if (route.request().headers()['authorization'] !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') return route.fulfill({ status: 200, contentType: 'text/event-stream', body: ': ready\n\n' });
    requests.push([route.request().method(), path]);
    if (path === '/api/settings/hidden-projects') {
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
  console.log('sidebar-cleanup ok');
} finally { await browser.close(); }
