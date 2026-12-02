import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const session = { id: 'sfixture', name: 'Fixture', role: 'hub', repo_cwd: 'fixture', profile_id: 'builtin-hub', provider_model: 'default' };
const { POLYCLAVE_CHROMIUM, POLYCLAVE_BROWSER_CHANNEL } = process.env;
const browser = await chromium.launch(POLYCLAVE_CHROMIUM ? { executablePath: POLYCLAVE_CHROMIUM } : POLYCLAVE_BROWSER_CHANNEL === 'chrome' ? { channel: 'chrome' } : {});
try {
  for (const [width, height] of [[1440, 900], [375, 812]]) {
    const tickets = ['t1', 't2', 't3'].map(id => ({ id, hub: session.id, repo: 'fixture', used: 1, limit: 3, status: 'active' }));
    const calls = [];
    let refuse = true;
    const page = await browser.newPage({ viewport: { width, height } });
    await page.route('**/*', async route => {
      const path = new URL(route.request().url()).pathname;
      const json = (body, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
      if (path.startsWith('/api/')) {
        if (path === '/api/events') return route.fulfill({ contentType: 'text/event-stream', body: ': ready\n\n' });
        if (path === '/api/sessions') return json([session]);
        if (path === '/api/tickets') return json(tickets);
        if (path === '/api/runs') return json([{ id: 'r3', ticket_id: 't3', hub_session_id: session.id, status: 'running', vendor: 'codex', instructions: 'busy', current_attempt: 1, max_attempts: 1 }]);
        if (path === '/api/pause') return json({ paused: false });
        const match = path.match(/^\/api\/tickets\/(t[12])\/close$/);
        if (match) {
          const body = JSON.parse(route.request().postData()); calls.push([match[1], body.status]);
          if (refuse) return json({ message: 'A dispatch is still reserved' }, 409);
          const ticket = tickets.find(t => t.id === match[1]); ticket.status = body.status; return json(ticket);
        }
        return json([]);
      }
      const file = path === '/' ? 'index.html' : path.slice(1), exact = resolve(root, file);
      if (!exact.startsWith(root + sep)) return route.fulfill({ status: 403, body: '' });
      return route.fulfill({ body: await readFile(exact), contentType: file.endsWith('.css') ? 'text/css' : file.endsWith('.js') ? 'text/javascript' : 'text/html' });
    });
    await page.addInitScript(() => sessionStorage.setItem('pc-session', 'f'.repeat(32)));
    await page.goto('http://127.0.0.1:4310/?visit=1');
    await page.waitForFunction(() => document.getElementById('connection')?.textContent === 'Local daemon connected');
    if (width === 375) await page.getByRole('button', { name: 'Inspect', exact: true }).click();
    const row = id => page.locator('.ticket-row').filter({ hasText: id });
    assert.equal(await row('t3').getByRole('button', { name: 'Close', exact: true }).count(), 0);
    await row('t1').getByRole('button', { name: 'Close', exact: true }).click();
    await row('t1').getByRole('button', { name: 'Cancel', exact: true }).click();
    assert.equal(calls.length, 0);
    await row('t1').getByRole('button', { name: 'Close', exact: true }).click();
    await row('t1').getByRole('button', { name: 'Done', exact: true }).press('Escape');
    assert.equal(await row('t1').getByRole('button', { name: 'Close', exact: true }).isVisible(), true);
    assert.equal(await row('t1').getByRole('button', { name: 'Done', exact: true }).count(), 0);
    assert.equal(calls.length, 0);
    await row('t1').getByRole('button', { name: 'Close', exact: true }).click();
    await row('t1').getByRole('button', { name: 'Done', exact: true }).click();
    await page.locator('#notice').getByText(/A dispatch is still reserved/).waitFor();
    refuse = false;
    await row('t1').getByRole('button', { name: 'Close', exact: true }).click();
    await row('t1').getByRole('button', { name: 'Done', exact: true }).click();
    await row('t1').getByText(/done/).waitFor();
    await row('t2').getByRole('button', { name: 'Close', exact: true }).click();
    await row('t2').getByRole('button', { name: 'Cancel ticket', exact: true }).click();
    await row('t2').getByText(/cancelled/).waitFor();
    assert.deepEqual(calls, [['t1', 'done'], ['t1', 'done'], ['t2', 'cancelled']]);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    await page.close();
    console.log('ticket close ' + width + 'x' + height + ' ok');
  }
} finally { await browser.close(); }
