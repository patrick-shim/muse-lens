// The file of third-party licenses that goes into the app, for both systems.
// `muselens licenses` prints it. build.mjs says which packages are in the program,
// scrapper-notices (scrapper-server) collects their texts and those of the Rust libraries.
import { execFileSync } from 'node:child_process';
import { readFile, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = fileURLToPath(new URL('..', import.meta.url));
const repository = join(app, '..', '..');

/** `licenses`: the folder of the license files that lie beside the native image processor. */
export async function writeNotices({ target, cargoTarget, licenses, output }) {
  const packages = JSON.parse(await readFile(join(app, 'out', 'test', 'bundled.json'), 'utf8'));
  const server = join(repository, 'scrapper-server', 'Cargo.toml');
  const engine = join(app, '..', 'engine', 'Cargo.toml');
  // Not what the Finder leaves behind, such as .DS_Store.
  const files = (await readdir(licenses))
    .filter((name) => !name.startsWith('.'))
    .map((name) => `${name}=${join(licenses, name)}`);
  files.push(`Electron=${join(app, 'node_modules', 'electron', 'dist', 'LICENSE')}`);
  const words = join(repository, 'scrapper-server', 'crates', 'core', 'src', 'clip', 'LICENSE');
  files.push(`CLIP=${words}`);
  execFileSync(
    'cargo',
    [
      '+1.90.0', 'run', '--release', '--locked', '--manifest-path', server,
      '-p', 'scrapper-release', '--bin', 'scrapper-notices', '--',
      '--target', target,
      '--cargo', `${engine}=scrapper-client-engine`,
      '--cargo', `${server}=scrapper-cli`,
      ...packages.flatMap((folder) => ['--npm', join(app, folder)]),
      ...files.flatMap((file) => ['--file', file]),
      '--output', output,
    ],
    { stdio: 'inherit', env: { ...process.env, CARGO_TARGET_DIR: cargoTarget } },
  );
}
