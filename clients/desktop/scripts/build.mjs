// Builds the whole app into out/. The result needs no node_modules at run time: a package
// holds package.json, out/ and nothing else.
import { rm, readFile, writeFile, mkdir, readdir } from 'node:fs/promises';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
// `--platform mac|windows` picks the native host. Without it, the one of this system.
const flag = process.argv.indexOf('--platform');
const platform = flag >= 0 ? process.argv[flag + 1] : process.platform === 'win32' ? 'windows' : 'mac';
if (platform !== 'mac' && platform !== 'windows') throw new Error('--platform mac or windows');
await rm(at('out'), { recursive: true, force: true });
await mkdir(at('out/ui'), { recursive: true });
// When this app was made. Trials of one version differ in it only.
const define = { MUSELENS_MADE: String(Date.now()) };
const common = { define, bundle: true, logLevel: 'warning', legalComments: 'linked', absWorkingDir: at('.') };
// `--trial` names the version as try-mac.sh does, for the tests that need an app like the owner's.
const trial = {
  name: 'trial',
  setup(plugin) {
    if (process.argv.includes('--trial')) plugin.onLoad({ filter: /[\\/]src[\\/]shared[\\/]release\.ts$/ }, async ({ path }) => ({
      contents: (await readFile(path, 'utf8')).replace(/(CLIENT_VERSION = '[\d.]+)'/, "$1 개발'"), loader: 'ts',
    }));
  },
};
// What ends up in the program, to name whose work it is.
const inputs = new Set();
async function program(options) {
  const { metafile } = await build({ plugins: [trial], ...common, ...options, metafile: true });
  for (const input of Object.keys(metafile.inputs)) inputs.add(input);
}
await program({
  entryPoints: [at('src/main/main.ts')],
  outfile: at('out/main.js'),
  platform: 'node',
  format: 'esm',
  external: ['electron'],
  alias: { '#host': at(`src/host/${platform}.ts`) },
  nodePaths: [at('node_modules')],
});
await program({
  entryPoints: [at('src/main/preload.cts')],
  outfile: at('out/preload.cjs'),
  platform: 'node',
  format: 'cjs',
  external: ['electron'],
});
// What each host accepts, so the tests can check the requests the app builds for it. The
// check lives in the controller, which is built here with an empty Electron.
const noElectron = {
  name: 'no-electron',
  setup(plugin) {
    plugin.onResolve({ filter: /^electron$/ }, () => ({ path: 'electron', namespace: 'none' }));
    plugin.onLoad({ filter: /.*/, namespace: 'none' }, () => ({
      contents: 'export const app={},dialog={},nativeTheme={},shell={},safeStorage={},session={},powerMonitor={},protocol={},ipcMain={},Menu={},nativeImage={},Tray={},BrowserWindow={},WebContentsView={},powerSaveBlocker={},clipboard={},net={};',
    }));
  },
};
for (const system of ['mac', 'windows']) {
  await build({
    ...common,
    stdin: {
      contents: `import { command as check } from './controller/command';
        import { ${system} } from './${system}/system';
        export const command = (value) => check(value, ${system}.captionCommand);`,
      resolveDir: at('src/host'),
      loader: 'ts',
    },
    plugins: [noElectron],
    outfile: at(`out/test/host-${system}.mjs`),
    platform: 'node',
    format: 'esm',
    banner: { js: "import { createRequire } from 'node:module'; const require = createRequire(import.meta.url);" },
  });
}
// The parts of the host on their own. They share one copy of what they have in common.
await build({
  ...common,
  entryPoints: ['base/awake-limit', 'base/browser-name', 'base/contracts', 'base/protocol', 'base/storage', 'base/trace', 'browser/addresses', 'captions/computers', 'captions/desk', 'captions/program', 'controller/recovery', 'engine/arguments', 'engine/engine', 'instagram/instagram', 'mac/files', 'mac/system', 'windows/files', 'windows/system'].map((n) => at(`src/host/${n}.ts`)),
  outdir: at('out/test/host'),
  outbase: at('src/host'),
  outExtension: { '.js': '.mjs' },
  splitting: true,
  plugins: [noElectron],
  platform: 'node',
  format: 'esm',
});
// The pure modules on their own, for the tests.
await build({
  ...common,
  entryPoints: [
    'base/login-item', 'base/machine', 'base/own', 'base/report', 'base/room',
    'captions/captions',
    'collecting/by-rota', 'collecting/by-schedule', 'collecting/engine-backend', 'collecting/engine-view', 'collecting/in-turn', 'collecting/login-watch', 'collecting/no-network', 'collecting/outage', 'collecting/refusal', 'collecting/refusals', 'collecting/schedule', 'collecting/sign-in',
    'logs/log',
    'photos/collections', 'photos/dropped', 'photos/face-files', 'photos/faces', 'photos/judged', 'photos/photo-trial', 'photos/photos', 'photos/pictures',
    'requests/commands', 'requests/control', 'requests/requests',
    'server/app-settings', 'server/day-full', 'server/directory', 'server/health', 'server/library', 'server/versions',
    'upkeep/data-copy', 'upkeep/second-start', 'upkeep/start-refused',
    'window/alarms', 'window/presence', 'window/screen-again',
  ].map((n) => at(`src/main/${n}.ts`)).concat(
    ['presentation', 'collecting', 'computers', 'history', 'icons', 'line', 'ticker'].map((n) => at(`src/shared/${n}.ts`)),
  ),
  outdir: at('out/test'),
  entryNames: '[name]',
  platform: 'node',
  format: 'esm',
  outExtension: { '.js': '.mjs' },
});
// With a real Electron, for its test.
await build({ ...common, entryPoints: [at('src/main/window/server-screens.ts')], outfile: at('out/test/server-screens.mjs'), platform: 'node', format: 'esm', external: ['electron'] });
await program({
  entryPoints: [at('src/renderer/main.tsx')],
  outfile: at('out/ui/ui.js'),
  platform: 'browser',
  format: 'iife',
  jsx: 'automatic',
  minify: true,
  loader: { '.woff2': 'file' },
  // ui is source outside this folder: it must use the React of this program.
  alias: { react: at('node_modules/react'), 'react-dom': at('node_modules/react-dom') },
  nodePaths: [at('node_modules')],
  define: { ...define, 'process.env.NODE_ENV': '"production"' },
});
const { name: product } = JSON.parse(await readFile(at('../../release.json'), 'utf8'));
await writeFile(at('out/ui/index.html'), (await readFile(at('ui/index.html'), 'utf8')).replace('%PRODUCT_NAME%', product));
await writeFile(at('out/mode.json'), JSON.stringify({ platform }) + '\n');
// The packages in the program: everything from node_modules, and source of ours that carries
// a license of somebody else, such as the icons in ui. See notices.mjs.
const bundled = new Set();
for (const input of inputs) {
  if (input.includes(':')) continue;
  const path = join(at('.'), input);
  const installed = /^(.*[\\/]node_modules[\\/](?:@[^\\/]+[\\/])?[^\\/]+)/.exec(path);
  if (installed) {
    bundled.add(installed[1]);
    continue;
  }
  for (let folder = dirname(path); folder !== dirname(folder); folder = dirname(folder)) {
    const names = await readdir(folder);
    if (!names.includes('package.json')) continue;
    if (names.some((name) => name.startsWith('LICENSE'))) bundled.add(folder);
    break;
  }
}
await mkdir(at('out/test'), { recursive: true });
await writeFile(
  at('out/test/bundled.json'),
  JSON.stringify([...bundled].map((folder) => relative(at('.'), folder)).sort(), null, 2) + '\n',
);
