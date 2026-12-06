import assert from 'node:assert/strict';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-12-05T18:00:00Z';

async function runScenario(browser, { width, height, lang }) {
  let liveTurn = {
    id: 7,
    started_at: '2026-12-05T17:57:00Z',
    work_secs: 180,
    quiet_secs: 12,
  };
  const cancelCalls = [];
  let sseController = null;

  const session = () => ({
    id: 's1',
    name: 's1',
    role: 'hub',
    vendor: null,
    repo_cwd: '/work/polyclave',
    profile_id: 'builtin-hub',
    provider_model: 'default',
    rolling_summary: '',
    agent_thread_id: null,
    created_at: time,
    live_turn: liveTurn,
  });

  async function handle(route) {
    const req = route.request();
    const path = new URL(req.url()).pathname;
    const json = (body, status = 200) =>
      route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
    if (path.startsWith('/api/')) {
      if (req.headers().authorization !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
      if (path === '/api/events') {
        const body = liveTurn
          ? ': ready\n\n'
          : 'event: change\nid: 1\ndata: {"seq":1,"topic":"Turn","key":"7","payload":{"id":7,"status":"cancelled"}}\n\n';
        return route.fulfill({ status: 200, contentType: 'text/event-stream', body });
      }
      if (path === '/api/sessions') return json([session()]);
      if (path === '/api/sessions/s1/cancel' && req.method() === 'POST') {
        cancelCalls.push(path);
        liveTurn = null;
        return json({ accepted: true });
      }
      if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: time });
      return json([]);
    }
    const file = path === '/' ? 'index.html' : path.slice(1);
    const exact = resolve(root, file);
    if (!exact.startsWith(root + sep)) return route.fulfill({ status: 403, body: '' });
    const type = file.endsWith('.css')
      ? 'text/css'
      : file.endsWith('.js')
        ? 'text/javascript'
        : 'text/html';
    return route.fulfill({ body: await readFile(exact), contentType: type });
  }

  const context = await browser.newContext({ viewport: { width, height }, locale: lang });
  const errors = [];
  await context.route('**/*', handle);
  await context.addInitScript(pref => {
    sessionStorage.setItem('pc-session', 'f'.repeat(32));
    localStorage.setItem('pc-lang', pref);
  }, lang);
  const page = await context.newPage();
  page.on('pageerror', err => errors.push(err.message));
  await page.goto('http://127.0.0.1:4310/?visit=1');
  await page.waitForFunction(
    () => document.getElementById('conn-dot')?.dataset.state === 'online',
    null,
    { timeout: 10000 },
  );

  // Live turn line is visible and shows work time + quiet time in the chosen language, even with no stream text.
  await page.locator('#live').waitFor({ state: 'visible', timeout: 5000 });
  assert.equal(await page.locator('#stream').textContent(), '');
  const timing = await page.locator('#live-timing').textContent();
  if (lang === 'zh-CN') {
    assert.match(timing ?? '', /已工作 3 分钟 · 静默 1[23] 秒/);
  } else {
    assert.match(timing ?? '', /working 3 min · quiet 1[23] s/);
  }

  // Trigger a second render while the stream is silent; only one 1s timer must run and count up once per second.
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await page.waitForFunction(
    () => document.getElementById('conn-dot')?.dataset.state === 'online',
    null,
    { timeout: 10000 },
  );
  const timingBefore = await page.locator('#live-timing').textContent();
  const startedAt = Date.now();
  // Wait for the line to move rather than for a fixed delay: a loaded runner may take
  // well over a second to run the first tick.
  await page.waitForFunction(
    (prev) => document.getElementById('live-timing')?.textContent !== prev,
    timingBefore,
    { timeout: 8000 },
  );
  const timingAfter = await page.locator('#live-timing').textContent();
  const wallSecs = (Date.now() - startedAt) / 1000;
  const quietSecs = (s) => Number((s ?? '').match(/(\d+)\s*(?:s|秒)/)?.[1]);
  const advance = quietSecs(timingAfter) - quietSecs(timingBefore);
  assert.ok(advance >= 1, `timing line should count up: ${timingBefore} -> ${timingAfter}`);
  assert.ok(
    advance <= wallSecs + 1.5,
    `one timer should advance about one second per second: ${advance}s in ${wallSecs.toFixed(2)}s (${timingBefore} -> ${timingAfter})`,
  );

  // Stop control is visible with >= 32 px touch target.
  const stopBtn = page.locator('#live-stop');
  await stopBtn.waitFor({ state: 'visible', timeout: 5000 });
  const box = await stopBtn.boundingBox();
  assert.ok(box && box.height >= 32 && box.width >= 32, `stop button too small: ${JSON.stringify(box)}`);

  // At 375 px, no visible horizontal overflow inside #live.
  if (width <= 375) {
    const wide = await page.locator('#live').evaluate(el =>
      [el, ...el.querySelectorAll('*')]
        .filter(n => n.clientWidth > 0 && n.scrollWidth > n.clientWidth + 1 && getComputedStyle(n).overflowX === 'visible')
        .map(n => n.tagName + (n.id ? '#' + n.id : '')),
    );
    assert.deepEqual(wide, [], 'visible overflow in #live at 375px');
  }

  // Clicking Stop posts to /api/sessions/s1/cancel exactly once, and when the turn ends the line disappears.
  await stopBtn.click();
  // The POST is asynchronous: wait for it instead of assuming it landed.
  const cancelDeadline = Date.now() + 8000;
  while (cancelCalls.length === 0) {
    assert.ok(Date.now() < cancelDeadline, 'Stop never reached /api/sessions/s1/cancel');
    await page.waitForTimeout(50);
  }
  assert.deepEqual(cancelCalls, ['/api/sessions/s1/cancel'], 'Stop must post exactly once');

  // Trigger SSE reconnect / change event so the UI syncs the ended turn without polling.
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await page.waitForFunction(
    () => document.getElementById('live')?.hidden === true,
    null,
    { timeout: 10000 },
  );
  // Hiding the live box clears the timer so the timing text stops changing.
  const timingHidden = await page.locator('#live-timing').textContent();
  await page.waitForTimeout(1150);
  assert.equal(await page.locator('#live-timing').textContent(), timingHidden);
  assert.equal(cancelCalls.length, 1);
  assert.deepEqual(errors, []);
  await context.close();
  void sseController;
}

const { POLYCLAVE_CHROMIUM, POLYCLAVE_BROWSER_CHANNEL } = process.env;
const browser = await chromium.launch(
  POLYCLAVE_CHROMIUM
    ? { executablePath: POLYCLAVE_CHROMIUM }
    : POLYCLAVE_BROWSER_CHANNEL === 'chrome'
      ? { channel: 'chrome' }
      : {},
);
try {
  await runScenario(browser, { width: 1440, height: 900, lang: 'en' });
  await runScenario(browser, { width: 1440, height: 900, lang: 'zh-CN' });
  await runScenario(browser, { width: 375, height: 812, lang: 'en' });
  await runScenario(browser, { width: 375, height: 812, lang: 'zh-CN' });
} finally {
  await browser.close();
}
console.log('turn-liveness ok');
