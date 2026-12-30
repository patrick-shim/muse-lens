import { packager } from '@electron/packager';
import { FuseV1Options, FuseVersion, flipFuses } from '@electron/fuses';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cp, lstat, mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { verifyBrowserProbeBinding } from '../../../desktop/scripts/engine-binding.mjs';
import { writeNotices } from '../../../desktop/scripts/notices.mjs';
import { check as checkPaths } from '../../../../scripts/build-paths.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const client = dirname(root);
const app = resolve(client, '..', 'desktop');
// What both systems have in common.
const shared = resolve(client, '..', 'shared');
const [work, arch, engine, commands, processing] = process.argv.slice(2);
if (
  process.argv.length !== 7 ||
  process.platform !== 'win32' ||
  !['x64', 'arm64'].includes(arch) ||
  ![work, engine, commands, processing].every((path) => isAbsolute(path) && resolve(path) === path)
)
  throw Error('Use Scripts/Build-Windows.ps1 on Windows.');

const machine = arch === 'arm64' ? 0xaa64 : 0x8664;
async function verifyExecutable(path) {
  const entry = await lstat(path);
  if (!entry.isFile() || entry.isSymbolicLink())
    throw Error('Native package entry is not a regular file.');
  const bytes = await readFile(path);
  const header = bytes.length >= 64 ? bytes.readUInt32LE(60) : 0;
  if (
    header < 64 ||
    header + 6 > bytes.length ||
    bytes.readUInt16LE(0) !== 0x5a4d ||
    bytes.readUInt32LE(header) !== 0x4550 ||
    bytes.readUInt16LE(header + 4) !== machine
  )
    throw Error('Native package entry has an unexpected PE architecture.');
}

// Writes the captions, also while the app is closed. The app puts it into its own folder.
const captions = join(dirname(engine), 'muselens-captions.exe');
const processor = join(processing, 'muselens-processor.exe');
const dlls = (await readdir(processing)).filter((name) => /^onnxruntime(?:_providers_\w+)?\.dll$/i.test(name));
if (!dlls.includes('onnxruntime.dll')) throw Error('ONNX Runtime library is missing.');
for (const path of [engine, commands, captions, processor, ...dlls.map((name) => join(processing, name))])
  await verifyExecutable(path);

// GitHub's machines are administrators, so no test there would notice.
for (const path of [engine, commands, captions, processor])
  if (!/<requestedExecutionLevel\s+level=['"]asInvoker['"]/.test((await readFile(path)).toString('latin1')))
    throw Error(`${basename(path)} does not say that it needs no administrator. Link it with /MANIFEST:EMBED.`);

// It runs from another folder, where the libraries of C++ of this one do not lie.
if (/vcruntime|msvcp/i.test((await readFile(captions)).toString('latin1')))
  throw Error('The caption program needs the C++ runtime. Build it with crt-static.');

// Where Build-Windows.ps1 let cargo write, which may be a folder that stays.
const cargoTarget = process.env.CARGO_TARGET_DIR ?? join(work, 'cargo');
const stage = join(work, 'package-source');
await mkdir(stage);
// The app of both systems, built with `node scripts/build.mjs`. This folder only
// supplies the packager and the native parts.
const built = JSON.parse(await readFile(join(app, 'out', 'mode.json'), 'utf8'));
if (built.platform !== 'windows') throw Error('Build the app for Windows first.');
await cp(join(app, 'out'), join(stage, 'out'), {
  recursive: true,
  force: false,
  errorOnExist: true,
  filter: (source) => relative(join(app, 'out'), source).split(sep)[0] !== 'test',
});
await verifyBrowserProbeBinding({ engine });
const traceContract = join(shared, 'Resources', 'trace-contract.json');
const traceDigest = createHash('sha256').update(await readFile(traceContract)).digest('hex');
if (
  execFileSync(engine, ['--trace-contract-sha256'], {
    encoding: 'utf8',
    maxBuffer: 65,
    timeout: 5000,
    windowsHide: true,
  }) !== traceDigest + '\n'
)
  throw Error('Engine trace contract differs from the packaged host contract.');

const { name, version, main, devDependencies } = JSON.parse(
  await readFile(join(app, 'package.json'), 'utf8'),
);
await writeFile(join(stage, 'package.json'), JSON.stringify({
  name, version, main, type: 'module', private: true,
}));

// What people read, and the name of the program.
const { name: product } = JSON.parse(await readFile(resolve(client, '..', '..', 'release.json'), 'utf8'));
const icon = join(work, 'MuseLens.ico');
const png = await readFile(join(shared, 'Assets', 'AppIcon.iconset', 'icon_256x256.png'));
if (png.readUInt32BE(16) !== 256 || png.readUInt32BE(20) !== 256)
  throw Error('Expected a 256 by 256 application icon.');
const iconHeader = Buffer.alloc(22);
iconHeader.writeUInt16LE(1, 2);
iconHeader.writeUInt16LE(1, 4);
iconHeader.writeUInt16LE(1, 10);
iconHeader.writeUInt16LE(32, 12);
iconHeader.writeUInt32LE(png.length, 14);
iconHeader.writeUInt32LE(iconHeader.length, 18);
await writeFile(icon, Buffer.concat([iconHeader, png]), { flag: 'wx' });

const notices = join(work, 'THIRD-PARTY-NOTICES.txt');
await writeNotices({
  target: arch === 'arm64' ? 'aarch64-pc-windows-msvc' : 'x86_64-pc-windows-msvc',
  cargoTarget,
  licenses: join(processing, 'resources', 'Licenses'),
  output: notices,
});

const [bundle] = await packager({
  dir: stage,
  out: join(work, 'package'),
  tmpdir: work,
  name: product,
  executableName: product,
  platform: 'win32',
  arch,
  electronVersion: devDependencies.electron,
  appVersion: version,
  asar: true,
  overwrite: false,
  prune: false,
  icon,
  win32metadata: { CompanyName: product, ProductName: product, FileDescription: product },
  download: {
    cacheRoot: join(work, 'electron-cache'),
    checksums: JSON.parse(await readFile(join(app, 'node_modules', 'electron', 'checksums.json'), 'utf8')),
  },
  afterCopy: [
    async ({ buildPath }) => {
      const resources = dirname(buildPath);
      const helpers = join(resources, 'helpers');
      const processingResources = join(resources, 'processing');
      await mkdir(helpers);
      await cp(notices, join(resources, 'THIRD-PARTY-NOTICES.txt'));
      for (const path of [engine, commands, captions, processor, ...dlls.map((name) => join(processing, name))])
        await cp(path, join(helpers, basename(path)), { force: false, errorOnExist: true });
      await cp(join(processing, 'resources'), processingResources, {
        recursive: true,
        force: false,
        errorOnExist: true,
      });
      await cp(traceContract, join(processingResources, 'trace-contract.json'), { force: false, errorOnExist: true });
    },
  ],
});
const executable = join(bundle, `${product}.exe`);
await verifyExecutable(executable);
await flipFuses(executable, {
  version: FuseVersion.V1,
  strictlyRequireAllFuses: true,
  [FuseV1Options.RunAsNode]: false,
  [FuseV1Options.EnableCookieEncryption]: true,
  [FuseV1Options.EnableNodeOptionsEnvironmentVariable]: false,
  [FuseV1Options.EnableNodeCliInspectArguments]: false,
  [FuseV1Options.EnableEmbeddedAsarIntegrityValidation]: true,
  [FuseV1Options.OnlyLoadAppFromAsar]: true,
  [FuseV1Options.LoadBrowserProcessSpecificV8Snapshot]: false,
  [FuseV1Options.GrantFileProtocolExtraPrivileges]: false,
  [FuseV1Options.WasmTrapHandlers]: true,
});
for (const folder of new Set([work, dirname(cargoTarget)])) await checkPaths(bundle, folder);
