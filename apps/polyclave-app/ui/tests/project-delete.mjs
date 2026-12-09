import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-12-08T00:00:00Z';
let sessions;
let hidden;
let deletes;
let conflict;
const streams = new Set();
const server = createServer(async (req, res) => {
  const path = new URL(req.url, 'http://127.0.0.1').pathname;
  const json = (value, status = 200) => { res.writeHead(status, { 'content-type': 'application/json' }); res.end(JSON.stringify(value)); };
  if (path === '/api/events') {
    res.writeHead(200, { 'content-type': 'text/event-stream' }); res.write(': ready\n\n');
    streams.add(res); res.on('close', () => streams.delete(res)); return;
  }
  if (path.startsWith('/api/')) {
    let body = ''; for await (const chunk of req) body += chunk;
    if (path === '/api/settings/projects/delete') {
      const input = JSON.parse(body); deletes.push(input);
      if (conflict) return json({ message: 'A Run is still active' }, 409);
      sessions = sessions.filter(s => s.repo_cwd !== input.repo_cwd);
      hidden = hidden.filter(repo => repo !== input.repo_cwd);
      return json({ cleanup_errors: [] });
    }
    if (path === '/api/sessions') return json(sessions);
    if (path === '/api/settings/hidden-projects') return json(hidden);
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: time });
    return json([]);
  }
  try {
    const file = path === '/' ? 'index.html' : path.slice(1);
    const full = resolve(root, file);
    if (!full.startsWith(root + sep)) return json({}, 403);
    res.writeHead(200, { 'content-type': file.endsWith('.js') ? 'text/javascript' : file.endsWith('.css') ? 'text/css' : 'text/html' });
    res.end(await readFile(full));
  } catch { res.writeHead(404).end(); }
});
await new Promise(resolveListen => server.listen(0, '127.0.0.1', resolveListen));
const origin = `http://127.0.0.1:${server.address().port}`;
const { POLYCLAVE_CHROMIUM, POLYCLAVE_BROWSER_CHANNEL } = process.env;
const browser = await chromium.launch(POLYCLAVE_CHROMIUM ? { executablePath: POLYCLAVE_CHROMIUM } : POLYCLAVE_BROWSER_CHANNEL === 'chrome' ? { channel: 'chrome' } : {});
try {
  for (const width of [1440, 375]) {
    sessions = ['alpha', 'beta', 'hidden'].map((name, index) => ({ id: `s${index}`, name: `Hub ${name}`, role: 'hub', vendor: null, repo_cwd: `/work/${name}`, profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null, created_at: time }));
    hidden = ['/work/hidden']; deletes = []; conflict = false;
    const page = await browser.newPage({ viewport: { width, height: 812 } });
    await page.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));
    await page.goto(origin);
    if (width === 375) await page.locator('.mobile-nav [data-pane="work"]').click();
    await page.waitForSelector('.project-head[title="/work/alpha"]');
    await page.locator('#usage').click();
    const row = page.locator('.project-setting[data-repo="/work/alpha"]');
    await row.waitFor();
    assert.equal(await page.locator('.project-setting[data-repo="/work/hidden"] [data-project-delete]').count(), 1);
    await row.locator('[data-project-delete]').click();
    let dialog = page.locator('[data-project-delete-dialog]');
    await dialog.waitFor();
    assert.match(await dialog.textContent(), /alpha/);
    assert.match(await dialog.textContent(), /\/work\/alpha/);
    if (width === 375) {
      const dimensions = await dialog.evaluate(el => [el, ...el.querySelectorAll('button')].map(e => ({ left: e.getBoundingClientRect().left, right: e.getBoundingClientRect().right, scroll: e.scrollWidth, client: e.clientWidth })));
      for (const box of dimensions) { assert.ok(box.left >= 0 && box.right <= width); assert.ok(box.scroll <= box.client); }
    }
    await dialog.getByText('Cancel', { exact: true }).click();
    await dialog.waitFor({ state: 'detached' });
    assert.equal(deletes.length, 0);
    conflict = true;
    await row.locator('[data-project-delete]').click();
    dialog = page.locator('[data-project-delete-dialog]');
    await dialog.locator('[data-delete-confirm]').click();
    await dialog.getByRole('alert').waitFor();
    await page.waitForFunction(() => document.querySelector('[data-project-delete-dialog] [role="alert"]')?.textContent?.includes('A Run is still active'));
    assert.equal(await row.count(), 1);
    await dialog.getByText('Cancel', { exact: true }).click();
    await dialog.waitFor({ state: 'detached' });
    conflict = false; deletes = [];
    await row.locator('[data-project-delete]').click();
    dialog = page.locator('[data-project-delete-dialog]');
    await dialog.locator('[data-delete-confirm]').click();
    await dialog.waitFor({ state: 'detached' });
    assert.deepEqual(deletes, [{ repo_cwd: '/work/alpha' }]);
    await page.locator('#set-projects').waitFor();
    assert.equal(await row.count(), 0);
    await page.locator('#modal').evaluate(el => el.close());
    await page.locator('#projects').waitFor();
    assert.equal(await page.locator('.project-head[title="/work/alpha"]').count(), 0);
    await page.locator('#global-hub').click();
    if (width === 375) await page.locator('.mobile-nav [data-pane="chat"]').click();
    await page.locator('.overview').waitFor();
    assert.equal(await page.locator('[data-focus-key="ov-s0"]').count(), 0);
    await page.close();
  }
  console.log('project-delete ok');
} finally {
  await browser.close();
  for (const stream of streams) stream.end();
  server.closeAllConnections?.();
  await new Promise(resolveClose => server.close(resolveClose));
}
