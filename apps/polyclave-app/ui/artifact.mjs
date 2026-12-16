// The receipt binds the complete asset tree to the inputs of this UI build.
// It detects stale or partial builds, not a malicious builder.
import { createHash } from 'node:crypto';
import { lstatSync, readdirSync, readFileSync, realpathSync } from 'node:fs';
import { basename, join } from 'node:path';

export const inputs = ['index.html', 'build.mjs', 'artifact.mjs', 'tsconfig.json', 'package.json', 'package-lock.json'];
export const receipt = '.polyclave-ui.sha256';
export const bootstrap = "import './assets/app.js';\n";
const sha = bytes => createHash('sha256').update(bytes).digest('hex');

function digest(files) {
  return sha(JSON.stringify([...files.keys()].sort().map(name => [name, sha(files.get(name))])));
}

// Mirror Tauri's asset keys: directory contents are rooted at /, individual
// files are flattened to their basename. A collision is not a verifiable build.
export function collect(paths) {
  const files = new Map();
  function visit(path, key) {
    const stat = lstatSync(path);
    if (stat.isDirectory()) {
      for (const child of readdirSync(path)) visit(join(path, child), key ? key + '/' + child : child);
    } else {
      if (!stat.isFile() || files.has(key)) throw Error('Invalid or duplicate UI asset: ' + key);
      files.set(key, readFileSync(path));
    }
  }
  // Resolve before joining children, including through symlink/.. components.
  for (const input of paths) {
    const path = realpathSync.native(input);
    visit(path, lstatSync(path).isDirectory() ? '' : basename(input));
  }
  return files;
}

export function sourceId(ui) {
  const files = collect([join(ui, 'src')]);
  for (const name of inputs) files.set('../' + name, readFileSync(join(ui, name)));
  return digest(files);
}

export function buildId(ui, files) {
  function required(name) {
    const data = files.get(name);
    if (!data?.toString().trim()) throw Error('Missing or empty UI asset: ' + name);
    return data;
  }
  const html = required('index.html');
  if (!html.equals(readFileSync(join(ui, 'index.html'))) ||
      !html.includes('<script type="module" src="/app.js">') ||
      required('app.js').toString() !== bootstrap) {
    throw Error('Expected the current Polyclave UI entry and bootstrap, not a shell');
  }
  required('assets/app.js');
  required('assets/vendor/qrcode-generator.js');
  for (const [, css] of html.toString().matchAll(/<link rel="stylesheet" href="\/([^"]+)"/g)) required(css);
  // tsconfig emits every non-declaration TS file, including nested modules.
  for (const name of collect([join(ui, 'src')]).keys()) {
    if (name.endsWith('.ts') && !name.endsWith('.d.ts')) required('assets/' + name.slice(0, -3) + '.js');
  }
  files.delete(receipt);
  return sourceId(ui) + ':' + digest(files);
}
