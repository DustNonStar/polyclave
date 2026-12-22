// Settings with and without stored evolution suggestions: listed and rolled back,
// never created or applied.
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-12-08T00:00:00Z';
const row = (id, title, status) => ({ id, kind: 'routing', title, rationale: 'Stored by an older version of the daemon', payload_json: {}, status, supersedes_id: null, created_at: time, updated_at: time });
let rows;
let posts;
let refreshed; // Called when the page has stored the rows it read after a rollback.
const server = createServer(async (req, res) => {
  const path = new URL(req.url, 'http://127.0.0.1').pathname;
  const json = (value, status = 200) => { res.writeHead(status, { 'content-type': 'application/json' }); res.end(JSON.stringify(value)); };
  if (path === '/api/events') { res.writeHead(200, { 'content-type': 'text/event-stream' }); res.write(': ready\n\n'); return; }
  if (path.startsWith('/api/')) {
    if (req.method === 'POST') posts.push(path);
    const rollback = /^\/api\/evolution\/suggestions\/([^/]+)\/rollback$/.exec(path);
    if (rollback) { const found = rows.find(r => r.id === rollback[1]); found.status = 'rolled_back'; return json(found); }
    if (path === '/api/evolution/suggestions') return json(rows);
    // The page asks for messages only after it stored the other answers.
    if (path.endsWith('/messages') && posts.length) refreshed?.();
    if (path === '/api/sessions') return json([{ id: 's0', name: 'Hub alpha', role: 'hub', vendor: null, repo_cwd: '/work/alpha', profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null, created_at: time }]);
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
    for (const stored of [true, false]) {
      rows = stored ? [row('e2', 'Still proposed', 'proposed'), row('e1', 'Applied earlier', 'applied')] : [];
      posts = [];
      const page = await browser.newPage({ viewport: { width, height: 812 } });
      await page.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));
      await page.goto(origin);
      if (width === 375) await page.locator('.mobile-nav [data-pane="work"]').click();
      await page.waitForSelector('.project-head[title="/work/alpha"]');
      await page.locator('#usage').click();
      const section = page.locator('#set-evolution');
      await section.locator('[data-focus-key="save-skill"]').waitFor();
      assert.equal(await section.locator('.pill-tag').count(), rows.length);
      for (const r of rows) assert.equal(await section.getByText(r.title, { exact: true }).count(), 1);
      assert.equal(await section.getByRole('button', { name: /distill|^apply$/i }).count(), 0);
      const rollback = section.getByRole('button', { name: 'Rollback', exact: true });
      assert.equal(await rollback.count(), stored ? 1 : 0);
      const fits = () => section.evaluate(el => [el, ...el.querySelectorAll('.card, button')].every(e => e.scrollWidth <= e.clientWidth + 1 && e.getBoundingClientRect().right <= window.innerWidth + 1));
      assert.ok(await fits());
      if (stored) {
        const synced = new Promise(done => { refreshed = done; });
        await rollback.click();
        await synced;
        // An open settings window keeps its content, so open it again.
        await page.getByRole('button', { name: 'Close', exact: true }).click();
        await page.locator('#usage').click();
        await section.getByText('rolled_back', { exact: true }).waitFor();
        assert.equal(await rollback.count(), 0);
        assert.deepEqual(posts, ['/api/evolution/suggestions/e1/rollback']);
        assert.ok(await fits());
      }
      await page.close();
    }
  }
} finally {
  await browser.close();
  server.closeAllConnections();
  server.close();
}
console.log('evolution settings: ok');
