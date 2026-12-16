// node --test apps/polyclave-app/src-tauri/tests/desktop-package.mjs
// Native follow-up on both macOS and Windows: run cargo check/test without
// dist, then cargo tauri build with missing, stale, shell and fresh UI builds.
// Repeat with an explicit copied frontendDist and open the packaged main
// window offline to check JS, styles, navigation and the local QR encoder.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import test from 'node:test';

const desktop = dirname(import.meta.dirname);
const ui = join(desktop, '../ui');

function run(cwd, args, env = {}) {
  return spawnSync(process.execPath, args, {
    cwd, env: { SystemRoot: process.env.SystemRoot, ...env }, encoding: 'utf8'
  });
}

function ok(result) {
  assert.equal(result.status, 0, result.stderr);
}

function rejected(result, reason) {
  assert.equal(result.status, 1, result.stderr);
  assert.match(result.stderr, reason);
}

// Exercise the real build and verification scripts with a synthetic tsc
// output tree, without relying on node_modules, dist or a native target.
function fixture(t) {
  const dir = mkdtempSync(join(tmpdir(), 'polyclave-ui-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const app = join(dir, 'src-tauri');
  const src = join(dir, 'ui');
  const dist = join(src, 'dist');
  const put = (name, value) => {
    const path = join(dir, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, value);
  };
  for (const name of ['tauri.conf.json', 'verify-frontend.mjs']) put('src-tauri/' + name, readFileSync(join(desktop, name)));
  for (const name of ['build.mjs', 'artifact.mjs', 'tsconfig.json', 'package.json', 'package-lock.json', 'index.html']) {
    put('ui/' + name, readFileSync(join(ui, name)));
  }
  put('ui-shell/index.html', readFileSync(join(ui, '../ui-shell/index.html')));
  cpSync(join(ui, 'src/styles'), join(src, 'src/styles'), { recursive: true });
  put('ui/src/app.ts', 'import "./views/chat.js";');
  put('ui/src/views/chat.ts', 'export const text = "hi";');
  put('ui/node_modules/qrcode-generator/dist/qrcode.mjs', 'export default {};');
  ok(run(src, ['build.mjs', '--clean']));
  put('ui/dist/assets/app.js', 'import "./views/chat.js";');
  put('ui/dist/assets/views/chat.js', 'export const text = "hi";');
  ok(run(src, ['build.mjs']));
  const check = (config, target = 'macos') => run(app, ['verify-frontend.mjs'], {
    CARGO_CFG_TARGET_OS: target, ...(config && { TAURI_CONFIG: JSON.stringify(config) })
  });
  return { check, app, src, dir, dist, put };
}

test('Tauri merge order selects the actual directory, never an adjacent good build', t => {
  const { check, dir, dist, put } = fixture(t);
  ok(check());
  ok(check({ build: { devUrl: 'http://localhost:4310' } }, 'windows'));
  const shell = { build: { frontendDist: '../ui-shell' } };
  put('src-tauri/tauri.windows.conf.json', JSON.stringify(shell));
  rejected(check({ build: { features: [] } }, 'windows'), /entry and bootstrap/);
  ok(check({ build: { frontendDist: '../ui/dist' } }, 'windows'));
  ok(check(undefined, 'macos'));
  rejected(check(shell), /entry and bootstrap/);
  const copy = join(dir, 'explicit build');
  renameSync(dist, copy);
  rejected(check(), /ENOENT/);
  const selected = check({ build: { frontendDist: '../explicit build' } });
  ok(selected);
  assert.match(selected.stdout, /cargo:rerun-if-changed=\.\.\/explicit build/);
  ok(check({ build: { frontendDist: ['../explicit build'] } }));
});

test('a missing, remote, null or redirected entry cannot ship', t => {
  const { check, app } = fixture(t);
  rejected(run(app, ['verify-frontend.mjs'], {
    CARGO_CFG_TARGET_OS: 'macos', TAURI_ENV_TARGET_TRIPLE: 'x86_64-pc-windows-msvc'
  }), /targets disagree/);
  rejected(check({ build: { frontendDist: '../missing' } }), /ENOENT/);
  rejected(check({ build: { frontendDist: 'https://example.invalid' } }), /embeds no local UI/);
  rejected(check({ build: { frontendDist: null } }), /local desktop frontendDist/);
  rejected(check({ app: { windows: [{ label: 'main', url: 'placeholder.html' }] } }), /packaged index/);
});

test('the entry, bootstrap, nested modules, styles, vendor and receipt are mandatory', t => {
  const { check, dir, dist } = fixture(t);
  for (const name of ['index.html', 'app.js', 'assets/app.js', 'assets/views/chat.js',
                      'assets/vendor/qrcode-generator.js', 'styles/base.css', '.polyclave-ui.sha256']) {
    const path = join(dist, name);
    const bytes = readFileSync(path);
    rmSync(path);
    rejected(check(), /Missing/);
    writeFileSync(path, bytes);
  }
  ok(check());
  cpSync(join(dir, 'ui-shell/index.html'), join(dist, 'index.html'));
  rejected(check(), /entry and bootstrap/);
});

test('timestamps cannot rescue stale sources or modified nonempty emitted modules', t => {
  const { check, src, put } = fixture(t);
  put('ui/dist/assets/views/chat.js', 'export const text = "old";');
  rejected(check(), /changed assets/);
  put('ui/dist/assets/views/chat.js', 'export const text = "hi";');
  ok(check());
  put('ui/src/views/chat.ts', 'export const text = "new";');
  rejected(check(), /stale UI sources/);
  rejected(run(src, ['build.mjs']), /ENOENT/);
  rejected(check(), /stale UI sources/);
});

test('a source edit during compilation cannot stamp stale tsc output as current', t => {
  const { check, src, dir, dist, put } = fixture(t);
  const emitted = join(dir, 'old-assets');
  renameSync(join(dist, 'assets'), emitted);
  ok(run(src, ['build.mjs', '--clean']));
  renameSync(emitted, join(dist, 'assets'));
  put('ui/src/views/chat.ts', 'export const text = "new";');
  rejected(run(src, ['build.mjs']), /inputs changed during the build/);
  rejected(check(), /Missing receipt/);
});
