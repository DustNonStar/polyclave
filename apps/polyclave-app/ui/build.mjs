import { copyFile, cp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { bootstrap, buildId, collect, receipt, sourceId } from './artifact.mjs';

const pending = 'dist/.polyclave-building';
if (process.argv.includes('--clean')) {
  await rm('dist', { recursive: true, force: true });
  await mkdir('dist');
  // npm run build runs tsc between the two invocations. Never re-stamp old
  // JS by just re-running the copy step after a source edit.
  await writeFile(pending, sourceId('.'));
} else {
  const before = await readFile(pending, 'utf8');
  await rm(pending);
  await copyFile('index.html', 'dist/index.html');
  await cp('src/styles', 'dist/styles', { recursive: true });
  await writeFile('dist/app.js', bootstrap);
  // The page loads no external scripts: the QR encoder ships inside dist.
  await mkdir('dist/assets/vendor', { recursive: true });
  await copyFile('node_modules/qrcode-generator/dist/qrcode.mjs', 'dist/assets/vendor/qrcode-generator.js');
  const id = buildId('.', collect(['dist']));
  if (id.split(':')[0] !== before) throw Error('UI inputs changed during the build; rebuild the UI');
  await writeFile('dist/' + receipt, id);
}
