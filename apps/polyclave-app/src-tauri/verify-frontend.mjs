// Run by build.rs in src-tauri. Do not substitute ui/dist when an override
// exists: generate_context! embeds the final Tauri config, not the default.
import { existsSync, readFileSync } from 'node:fs';
import { buildId, collect, inputs, receipt } from '../ui/artifact.mjs';

const read = path => JSON.parse(readFileSync(path, 'utf8'));
const object = value => value !== null && typeof value === 'object' && !Array.isArray(value);

// Tauri v2 uses JSON Merge Patch: base, target-specific file, TAURI_CONFIG.
function merge(base, patch) {
  if (!object(patch)) return patch;
  const result = Object.assign(Object.create(null), object(base) ? base : {});
  for (const [key, value] of Object.entries(patch)) {
    if (value === null) delete result[key];
    else result[key] = merge(result[key], value);
  }
  return result;
}

const target = process.env.CARGO_CFG_TARGET_OS;
if (!['macos', 'windows'].includes(target)) throw Error('Expected a desktop target');
// generate_context! uses the compiler host when Tauri did not set a target.
const triple = process.env.TAURI_ENV_TARGET_TRIPLE ?? process.env.HOST;
if (triple && !triple.includes(target === 'macos' ? 'apple-darwin' : 'windows')) {
  throw Error('Tauri and Cargo desktop targets disagree');
}
const platform = 'tauri.' + target + '.conf.json';
let config = read('tauri.conf.json');
if (existsSync(platform)) config = merge(config, read(platform));
if (process.env.TAURI_CONFIG !== undefined) {
  let patch;
  try {
    patch = JSON.parse(process.env.TAURI_CONFIG);
  } catch {
    throw Error('Expected valid JSON in TAURI_CONFIG');
  }
  config = merge(config, patch);
}

const main = config.app?.windows?.find(win => (win.label ?? 'main') === 'main');
const entry = (main?.url ?? 'index.html').split(/[?#]/, 1)[0];
if (!main || main.create === false || !['/', '/index.html', './index.html', 'index.html'].includes(entry)) {
  throw Error('Expected the main desktop window to load the packaged index.html');
}
const dist = config.build?.frontendDist ?? config.build?.['frontend-dist'];
// Tauri tries a URL before a directory for scalar values. A URL embeds no UI.
if (typeof dist === 'string' && URL.canParse(dist)) throw Error('A desktop URL embeds no local UI');
const paths = Array.isArray(dist) ? dist : [dist];
if (!paths.length || paths.some(path => typeof path !== 'string' || !path.trim() || /[\r\n]/.test(path))) {
  throw Error('Expected a local desktop frontendDist');
}
for (const path of [platform, ...paths, '../ui/src', ...inputs.map(name => '../ui/' + name)]) {
  console.log('cargo:rerun-if-changed=' + path);
}
const files = collect(paths);
const expected = files.get(receipt)?.toString();
if (buildId('../ui', files) !== expected) throw Error('Missing receipt, stale UI sources or changed assets');
