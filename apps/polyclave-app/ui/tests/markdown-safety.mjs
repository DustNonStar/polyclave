import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { resolve, sep } from 'node:path';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const root = resolve('dist');
const time = '2026-12-08T00:00:00Z';

const longMsg1 = 'Queued message one: ' + 'alpha-segment-'.repeat(22) + 'END-OF-QUEUED-ONE';
const longMsg2 = 'Queued message two: ' + 'beta-segment-'.repeat(22) + 'END-OF-QUEUED-TWO';
assert.ok(longMsg1.length > 300);
assert.ok(longMsg2.length > 300);

// Both sessions intentionally share turn id 11 with different work_secs so
// liveAnchor/liveTiming must key by sessionId as well as turnId.
const sessions = [
  {
    id: 'sA', name: 'Hub Alpha', role: 'hub', vendor: null, repo_cwd: '/work/alpha',
    profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null,
    created_at: time,
    live_turn: { id: 11, started_at: time, work_secs: 125, quiet_secs: 4 },
  },
  {
    id: 'sB', name: 'Hub Beta', role: 'hub', vendor: null, repo_cwd: '/work/beta',
    profile_id: 'builtin-hub', provider_model: 'default', rolling_summary: '', agent_thread_id: null,
    created_at: time,
    live_turn: { id: 11, started_at: time, work_secs: 30, quiet_secs: 1 },
  },
];

const messagesBySession = { sA: [
  { id: 1, source: 'user', text: '# Heading\n\n**bold r00000001** *italic* `r00000001`\n\n- item r00000001\n\n1. ordered\n\n> quote r00000001\n\n| head | value |\n| --- | --- |\n| cell r00000001 | ' + 'wide'.repeat(100) + ' |\n\n```\n<img src=x onerror=alert(1)>\n' + 'long'.repeat(400) + '\n```\n\n[link r00000001](https://example.com) [x](javascript:alert(1)) [x](data:text/html,evil) [x](vbscript:bad) [x](file:///tmp/bad) [x](/relative) [x](//example.com) <iframe> <object> <embed> <svg> <img src=x onerror=alert(1)> <script>alert(1)</script> <a href=javascript:alert(1)> `<b>`', queued: false, created_at: time },
  ...Array.from({ length: 5 }, (_, i) => ({ id: i + 2, source: 'host', text: 'notice ' + (i + 1), queued: false, created_at: time })),
  { id: 7, source: 'agent', text: '**agent markdown**', queued: false, created_at: time },
], sB: [] };

const runs = ['codex', 'claude', 'agy', 'dsh'].map((vendor, idx) => ({
  id: `r0000000${idx + 1}`,
  ticket_id: 't1',
  hub_session_id: 'sA',
  worker_session_id: `w-${vendor}`,
  request_id: `req-${vendor}`,
  repo_cwd: '/work/alpha',
  vendor,
  model: `${vendor}-model`,
  instructions: `Task for ${vendor}`,
  context_refs_json: null,
  base_branch: 'main',
  base_sha: '1'.repeat(40),
  status: 'done',
  current_attempt: 1,
  max_attempts: 3,
  accepted_attempt_id: null,
  detail: null,
  result_sha: '2'.repeat(40),
  observed_sha: '2'.repeat(40),
  result_source: 'agent',
  resolution: null,
  created_at: `2026-12-08T00:00:0${idx + 1}Z`,
  updated_at: `2026-12-08T00:00:0${idx + 1}Z`,
}));

runs.push({ ...runs[0], id: 'rffffffff', hub_session_id: 'sB' });

const clients = new Set();
let sseConnectCount = 0;
const unexpectedPaths = [];
let syncCount = 0;
let sBMessageCount = 0;
let eventSeq = 0;
const waiters = [];

function notifyWaiters() {
  for (let i = waiters.length - 1; i >= 0; i--) {
    const w = waiters[i];
    if (w.pred()) {
      waiters.splice(i, 1);
      w.resolve();
    }
  }
}

function waitFor(pred, ms, label) {
  if (pred()) return Promise.resolve();
  return new Promise((resolveWait, rejectWait) => {
    let entry;
    const timer = setTimeout(() => {
      const idx = waiters.indexOf(entry);
      if (idx !== -1) waiters.splice(idx, 1);
      rejectWait(new Error(`Timed out after ${ms}ms waiting for ${label}`));
    }, ms);
    entry = {
      pred,
      resolve: () => {
        clearTimeout(timer);
        resolveWait();
      },
    };
    waiters.push(entry);
  });
}

function pushSse(chunk) {
  for (const c of clients) {
    if (!c.destroyed && !c.writableEnded) c.write(chunk);
  }
}

const server = createServer(async (req, res) => {
  const path = new URL(req.url ?? '/', 'http://127.0.0.1').pathname;
  const json = (body, status = 200) => {
    res.writeHead(status, { 'content-type': 'application/json', 'cache-control': 'no-store' });
    res.end(JSON.stringify(body));
  };
  if (path.startsWith('/api/')) {
    if (req.headers.authorization !== 'Bearer ' + 'f'.repeat(32)) return json({}, 401);
    if (path === '/api/events') {
      res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-store' });
      res.write(': ready\n\n');
      clients.add(res);
      sseConnectCount++;
      notifyWaiters();
      res.on('close', () => clients.delete(res));
      return;
    }
    for await (const _ of req) { /* drain */ }
    if (path === '/api/sessions') {
      syncCount++;
      const snapshot = sessions.map(s => ({ ...s }));
      notifyWaiters();
      return json(snapshot);
    }
    const msgMatch = path.match(/^\/api\/sessions\/([^/]+)\/messages$/);
    if (msgMatch) {
      const sid = msgMatch[1];
      if (sid === 'sB') sBMessageCount++;
      notifyWaiters();
      return json(messagesBySession[sid] ?? []);
    }
    if (/^\/api\/sessions\/[^/]+\/memory$/.test(path)) return json([]);
    if (path === '/api/runs') return json(runs);
    if (path === '/api/pause') return json({ paused: false, reason: null, updated_at: time });
    return json([]);
  }
  if (!(path === '/' || path === '/app.js' || path.startsWith('/assets/') || path.startsWith('/styles/'))) unexpectedPaths.push(path);
  try {
    const file = path === '/' ? 'index.html' : path.slice(1);
    const exact = resolve(root, file);
    if (!exact.startsWith(root + sep)) return json({}, 403);
    const type = file.endsWith('.css') ? 'text/css' : file.endsWith('.js') ? 'text/javascript' : 'text/html';
    res.writeHead(200, { 'content-type': type, 'cache-control': 'no-store' });
    res.end(await readFile(exact));
  } catch {
    res.writeHead(404).end();
  }
});

await new Promise(r => server.listen(0, '127.0.0.1', r));
const origin = 'http://127.0.0.1:' + server.address().port;
const browser = await chromium.launch(process.env.POLYCLAVE_CHROMIUM ? { executablePath: process.env.POLYCLAVE_CHROMIUM } : process.env.POLYCLAVE_BROWSER_CHANNEL === 'chrome' ? { channel: 'chrome' } : {});
try {
  const context = await browser.newContext({ viewport: { width: 375, height: 812 } });
  await context.addInitScript(() => { sessionStorage.setItem('pc-session', 'f'.repeat(32)); localStorage.setItem('pc-lang', 'en'); });
  const page = await context.newPage();
  let dialogs = 0, external = 0;
  page.on('dialog', dialog => { dialogs++; void dialog.dismiss(); });
  await page.route('**/*', route => {
    if (new URL(route.request().url()).origin !== origin) { external++; return route.abort(); }
    return route.continue();
  });
  await page.goto(origin);
  const history = page.locator('#history');
  await history.waitFor();
  const body = history.locator('[data-kind="user"] .msg-body');
  await body.waitFor();
  for (const selector of ['h1', 'strong', 'em', 'code', 'pre code', 'ul li', 'ol li', 'blockquote', 'table th', 'table td', 'a']) assert.ok(await body.locator(selector).count(), selector);
  for (const selector of ['ul li', 'ol li']) {
    assert.notEqual(await body.locator(selector).first().evaluate(el => getComputedStyle(el).listStyleType), 'none', selector + ' marker');
  }
  const link = body.locator('a');
  assert.equal(await link.count(), 1);
  assert.equal(await link.getAttribute('href'), 'https://example.com');
  assert.equal(await link.getAttribute('rel'), 'noopener noreferrer');
  assert.equal(await link.getAttribute('target'), '_blank');
  assert.equal(await body.locator('strong .run-tag').count(), 1);
  assert.equal(await body.locator('li .run-tag').count(), 1);
  assert.equal(await body.locator('blockquote .run-tag').count(), 1);
  assert.equal(await body.locator('td .run-tag').count(), 1);
  assert.equal(await body.locator('code .run-tag').count(), 0);
  assert.equal(await link.locator('.run-tag').count(), 0);
  assert.equal(await history.locator('[data-kind=agent] .msg-body strong').textContent(), 'agent markdown');
  const bodies = history.locator('.msg-body');
  assert.ok(await bodies.count() > 0);
  assert.equal(await bodies.locator('script,img,iframe,object,embed,svg').count(), 0);
  assert.deepEqual(await bodies.evaluateAll(els => els.flatMap(el => [el, ...el.querySelectorAll('*')].flatMap(node => [...node.attributes].filter(attr => attr.name.startsWith('on')).map(attr => attr.name)))), []);
  for (const literal of ['<script>alert(1)</script>', '<img src=x onerror=alert(1)>', '<a href=javascript:alert(1)>', '<iframe>', '<object>', '<embed>', '<svg>', '[x](javascript:alert(1))', '[x](data:text/html,evil)', '[x](vbscript:bad)', '[x](file:///tmp/bad)', '[x](/relative)', '[x](//example.com)', '<b>']) assert.ok((await body.textContent()).includes(literal), literal);
  const unsafeMarkdown = ['[x](JavaScript:alert(1))', '[x](&#106;avascript:alert(1))', '[x]( javascript:alert(1))', '[x](//evil.example/x)', '![alt](https://example.com/a.png)'];
  for (const literal of unsafeMarkdown) {
    const result = await page.evaluate(async input => {
      const { richText } = await import('/assets/views/elements.js');
      const container = document.createElement('div');
      container.append(richText(input));
      document.body.append(container);
      const output = { text: container.textContent, images: container.querySelectorAll('img').length, unsafeLinks: [...container.querySelectorAll('a')].filter(link => !['http:', 'https:'].includes(new URL(link.href).protocol)).length };
      container.remove();
      return output;
    }, literal);
    assert.equal(result.text, literal);
    assert.equal(result.images, 0);
    assert.equal(result.unsafeLinks, 0);
  }
  assert.equal(dialogs, 0);
  assert.equal(external, 0);
  assert.deepEqual(unexpectedPaths, []);
  const duration = await page.evaluate(async () => {
    const { richText } = await import('/assets/views/elements.js');
    const start = performance.now();
    richText('a'.repeat(200 * 1024));
    return performance.now() - start;
  });
  assert.ok(duration < 1000, `render took ${duration}ms`);
  const adversarialDurations = await page.evaluate(async () => {
    const { richText } = await import('/assets/views/elements.js');
    const mixedLine = '# heading\n- list *emphasis*\n| head | value |\n| --- | --- |\n| cell | [link](https://example.com) |\n`code` **bold**\n';
    const inputs = [
      '*'.repeat(100 * 1024) + '['.repeat(100 * 1024),
      mixedLine.repeat(Math.ceil(200 * 1024 / mixedLine.length)).slice(0, 200 * 1024),
    ];
    return inputs.map(input => {
      const start = performance.now();
      richText(input);
      return performance.now() - start;
    });
  });
  for (const [index, elapsed] of adversarialDurations.entries()) assert.ok(elapsed < 1000, `adversarial render ${index} took ${elapsed}ms`);
  const overflow = await page.locator('main.conversation').evaluate(root => [root, ...root.querySelectorAll('*')].filter(el => el.clientWidth > 0 && el.scrollWidth > el.clientWidth && getComputedStyle(el).overflowX === 'visible').map(el => el.tagName + '.' + el.className));
  assert.deepEqual(overflow, []);
  await body.locator('strong .run-tag').click();
  await page.locator('#inspect .run-card').filter({ hasText: 'r00000001' }).waitFor({ state: 'visible' });
  await context.close();
} finally {
  await browser.close();
  for (const client of clients) client.destroy();
  await new Promise(resolve => server.close(resolve));
}
