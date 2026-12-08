import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-12-08T00:00:00Z';
const session = { id: 'sA', name: 'Hub', role: 'hub', repo_cwd: '/work/test', profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null, created_at: time };
const messages = [
  { id: 1, source: 'user', text: 'normal message', queued: false, created_at: time },
  { id: 2, source: 'user', text: 'queued review', metadata: { sender: 'reviewer' }, queued: true, created_at: time },
];
const received = [];
const clients = new Set();
const server = createServer(async (req, res) => {
  const path = new URL(req.url ?? '/', 'http://127.0.0.1').pathname;
  const json = (body, status = 200) => { res.writeHead(status, { 'content-type': 'application/json', 'cache-control': 'no-store' }); res.end(JSON.stringify(body)); };
  if (path.startsWith('/api/')) {
    if (req.headers.authorization !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') {
      res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-store' });
      res.write(': ready\n\n'); clients.add(res); res.on('close', () => clients.delete(res)); return;
    }
    let body = '';
    for await (const chunk of req) body += chunk;
    if (path === '/api/sessions') return json([session]);
    if (path === '/api/sessions/sA/messages') {
      if (req.method === 'POST') {
        const value = JSON.parse(body);
        received.push(value);
        if (value.text === 'review text') assert.deepEqual(value.metadata, { sender: 'reviewer' });
        const msg = { id: messages.length + 1, source: 'user', text: value.text, metadata: value.metadata, queued: false, created_at: time };
        messages.push(msg); return json(msg);
      }
      return json(messages);
    }
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: time });
    return json([]);
  }
  try {
    const file = path === '/' ? 'index.html' : path.slice(1);
    const exact = resolve(root, file);
    if (!exact.startsWith(root + sep)) return json({}, 403);
    const type = file.endsWith('.css') ? 'text/css' : file.endsWith('.js') ? 'text/javascript' : 'text/html';
    res.writeHead(200, { 'content-type': type, 'cache-control': 'no-store' }); res.end(await readFile(exact));
  } catch { res.writeHead(404).end(); }
});
await new Promise(r => server.listen(0, '127.0.0.1', r));
const origin = 'http://127.0.0.1:' + server.address().port;
const browser = await chromium.launch(process.env.POLYCLAVE_CHROMIUM ? { executablePath: process.env.POLYCLAVE_CHROMIUM } : process.env.POLYCLAVE_BROWSER_CHANNEL === 'chrome' ? { channel: 'chrome' } : {});
try {
  for (const [width, height] of [[1440, 900], [375, 812]]) {
    messages.splice(2); received.length = 0;
    const context = await browser.newContext({ viewport: { width, height } });
    await context.addInitScript(() => { sessionStorage.setItem('pc-session', 'f'.repeat(32)); localStorage.setItem('pc-lang', 'en'); });
    const page = await context.newPage();
    await page.goto(origin);
    await page.getByText('normal message').waitFor();
    assert.equal(await page.locator('#history .msg--user .msg-who').first().textContent(), 'You');
    assert.equal(await page.locator('#queued-list .queued-item--reviewer .queued-sender').textContent(), 'Merge reviewer');
    const toggle = page.getByRole('button', { name: 'Send as merge reviewer' });
    if (width === 375) {
      assert.equal(await toggle.textContent(), 'Send as merge reviewer');
      assert.equal(await toggle.evaluate(el => el.scrollWidth <= el.clientWidth), true);
    }
    await toggle.click();
    assert.equal(await toggle.getAttribute('aria-pressed'), 'true');
    await page.locator('#prompt').fill('review text');
    await page.locator('#compose').evaluate(form => form.requestSubmit());
    await page.waitForFunction(() => document.querySelector('#reviewer-toggle')?.getAttribute('aria-pressed') === 'false', null, { timeout: 5000 });
    await page.waitForFunction(() => [...document.querySelectorAll('#history .msg--reviewer')].some(el => el.textContent.includes('review text')), null, { timeout: 5000 });
    assert.equal(received.length, 1);
    assert.deepEqual(received[0].metadata, { sender: 'reviewer' });
    assert.equal(await page.locator('#history .msg--reviewer .msg-who').textContent(), 'Merge reviewer');
    if (width === 375) {
      const overflow = await page.locator('main.conversation').evaluate(root => [root, ...root.querySelectorAll('*')].filter(el => el.clientWidth > 0 && el.scrollWidth > el.clientWidth).map(el => el.tagName + '.' + el.className));
      assert.deepEqual(overflow, []);
    }
    await context.close();
  }
} finally {
  await browser.close();
  for (const client of clients) client.destroy();
  await new Promise(resolve => server.close(resolve));
}
