// What people install must not tell on which computer and in which folder it was made. The
// one place for both halves: the compiler leaves the folders out, and a package in which one
// is found all the same is refused.
//   node scripts/build-paths.mjs flags <build folder>     the value for CARGO_ENCODED_RUSTFLAGS
//   node scripts/build-paths.mjs check <package> <build folder>
// The server is built in a container, whose folders are the same everywhere.
import { readdir, readFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repository = resolve(dirname(fileURLToPath(import.meta.url)), '..');

/** The folders of this computer, and what stands in a program instead. */
export function folders(build, { home = homedir(), env = process.env } = {}) {
  return [
    // The compiler takes the last one that fits, so the wider ones come first.
    { folder: home, name: '/home', home: true },
    { folder: resolve(build), name: '/build' },
    { folder: repository, name: '/source' },
    { folder: env.CARGO_HOME ?? join(home, '.cargo'), name: '/cargo' },
    { folder: env.RUSTUP_HOME ?? join(home, '.rustup'), name: '/rust' },
  ];
}

/** Warnings stay errors. The value holds spaces safely, which RUSTFLAGS cannot. */
export const flags = (build, machine) =>
  ['-Dwarnings', ...folders(build, machine).map(({ folder, name }) => `--remap-path-prefix=${folder}=${name}`)].join('\x1f');

/** Every file of a package that names a folder of this computer. */
export async function check(packaged, build, machine = {}) {
  const { env = process.env } = machine;
  const spellings = folders(build, machine)
    // The home folder of GitHub's machines is nobody's, and Electron and ONNX Runtime were
    // made on such machines too.
    .filter(({ home }) => !home || env.GITHUB_ACTIONS !== 'true')
    .flatMap(({ folder }) => [folder, folder.replaceAll('\\', '/'), folder.replaceAll('\\', '\\\\')])
    .flatMap((text) => [Buffer.from(text), Buffer.from(text, 'utf16le')]);
  const found = [];
  for (const entry of await readdir(packaged, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const file = join(entry.parentPath, entry.name);
    const bytes = await readFile(file);
    if (spellings.some((text) => bytes.includes(text))) found.push(relative(packaged, file));
  }
  if (found.length) throw Error(`These files name a folder of this computer: ${found.join(', ')}`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [what, ...rest] = process.argv.slice(2);
  if (what === 'flags' && rest.length === 1) process.stdout.write(flags(rest[0]));
  else if (what === 'check' && rest.length === 2) await check(...rest);
  else throw Error('Expected: flags <build folder>, or check <package> <build folder>');
}
