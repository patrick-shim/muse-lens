import { packager } from '@electron/packager';
import { FuseVersion, FuseV1Options, flipFuses } from '@electron/fuses';
import { chmod, cp, lstat, mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { homedir } from 'node:os';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { verifyBrowserProbeBinding } from '../../../desktop/scripts/engine-binding.mjs';
import { writeNotices } from '../../../desktop/scripts/notices.mjs';
import { check as checkPaths } from '../../../../scripts/build-paths.mjs';
import { rewriteExecutableIdentity, verifyExecutableIdentity } from './executable-identity.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..'),
  parent = resolve(root, '..'),
  app = resolve(parent, '..', 'desktop'),
  // What both systems have in common.
  shared = resolve(parent, '..', 'shared');
// What people read, also as the file name of the app. The bundle ID and the program keep theirs.
const { name: product } = JSON.parse(await readFile(resolve(parent, '..', '..', 'release.json'), 'utf8'));
const output = process.argv[2];
import { candidateBuild as buildVersion } from './version.mjs';
const personal = process.argv[3] === '--personal';
if (process.argv.length !== 3 + Number(personal))
  throw Error('Expected a build root and optionally --personal');

const s = await lstat(output);
if (
  !s.isDirectory() ||
  s.isSymbolicLink() ||
  s.uid !== process.getuid() ||
  (s.mode & 0o777) !== 0o700
)
  throw Error('Unsafe output directory');
if (process.platform !== 'darwin' || process.arch !== 'arm64')
  throw Error('macOS arm64 host required');
const signingIdentity = personal ? '-' : process.env.MUSELENS_SIGNING_IDENTITY?.toUpperCase();
if (!personal) {
  if (!signingIdentity || !/^[0-9A-F]{40}$/.test(signingIdentity))
    throw Error(
      'Set MUSELENS_SIGNING_IDENTITY to the fingerprint of a persistent code-signing certificate.',
    );
  const identities = execFileSync('/usr/bin/security', ['find-identity', '-p', 'codesigning'], {
    encoding: 'utf8',
  }).split('\n');
  const availableIdentity = identities.some((line) => {
    const match = /^\s*\d+\)\s+([0-9A-F]{40})\s/i.exec(line);
    return match?.[1].toUpperCase() === signingIdentity;
  });
  if (!availableIdentity)
    throw Error('The selected certificate and its private key are unavailable for code signing.');
}
const signingTimestamp = personal ? 'none' : process.env.MUSELENS_SIGNING_TIMESTAMP;
if (signingTimestamp !== undefined && signingTimestamp !== 'none')
  throw Error('MUSELENS_SIGNING_TIMESTAMP may be unset or set to none for local signing.');
const engine = join(output, 'cargo-client', 'aarch64-apple-darwin', 'release', 'muselens-engine');
const commands = join(dirname(engine), 'muselens');
// Writes the captions, also while the app is closed. The app puts it into its own folder.
const captions = join(dirname(engine), 'muselens-captions');

await verifyBrowserProbeBinding({ engine });
const stage = join(output, 'package-source');
await mkdir(stage, { mode: 0o700 });
// The app of both systems, built with `node scripts/build.mjs`. This folder only
// supplies the packager and the native parts.
const built = JSON.parse(await readFile(join(app, 'out', 'mode.json'), 'utf8'));
if (built.platform !== 'mac') throw Error('Build the app for macOS first.');
await cp(join(app, 'out'), join(stage, 'out'), {
  recursive: true,
  force: false,
  errorOnExist: true,
  filter: (source) => relative(join(app, 'out'), source).split(sep)[0] !== 'test',
});
const p = JSON.parse(await readFile(join(app, 'package.json'), 'utf8'));
await writeFile(
  join(stage, 'package.json'),
  JSON.stringify({
    name: p.name,
    version: p.version,
    private: true,
    type: 'module',
    main: p.main,
  }) + '\n',
  { mode: 0o600 },
);
const icon = join(output, 'MuseLens.icns');
execFileSync(
  '/usr/bin/iconutil',
  ['-c', 'icns', join(shared, 'Assets', 'AppIcon.iconset'), '-o', icon],
  { stdio: 'inherit' },
);
const nativeRoot = join(output, personal ? 'worker-arm64' : 'native-processing');

function verifyArch(file, expected) {
  const archs = execFileSync('/usr/bin/lipo', ['-archs', file], { encoding: 'utf8' });
  if (archs.trim().split(/\s+/).sort().join(' ') !== expected)
    throw Error('Unexpected helper architecture');
}
verifyArch(engine, 'arm64');
verifyArch(commands, 'arm64');
verifyArch(captions, 'arm64');
verifyArch(join(nativeRoot, 'muselens-processor'), 'arm64');
verifyArch(join(nativeRoot, 'runtime/libonnxruntime.dylib'), 'arm64');

const notices = join(output, 'THIRD-PARTY-NOTICES.txt');
await writeNotices({
  target: 'aarch64-apple-darwin',
  cargoTarget: join(output, 'cargo-client'),
  licenses: join(shared, 'Resources', 'Licenses'),
  output: notices,
});

// Another one would be another app for macOS and for the installed versions.
const appIdentifier = 'kr.co.neostation.MuseLens';
const executableIdentity = new Map();
function plistValue(bundle, key) {
  return execFileSync('/usr/bin/plutil', ['-extract', key, 'raw', '-o', '-',
    join(bundle, 'Contents', 'Info.plist')], { encoding: 'utf8' }).trim();
}
async function electronExecutables(bundle) {
  if (plistValue(bundle, 'CFBundleIdentifier') !== appIdentifier ||
      plistValue(bundle, 'CFBundleExecutable') !== product)
    throw Error('Unexpected application identity');
  const result = [{ role: 'main', path: join(bundle, 'Contents/MacOS', product) }];
  const frameworks = join(bundle, 'Contents/Frameworks');
  const helpers = (await readdir(frameworks)).filter(name => name.endsWith('.app'));
  const allowed = ['', ' (GPU)', ' (Renderer)', ' (Plugin)'].map(suffix => `${product} Helper${suffix}`);
  if (!helpers.includes(`${product} Helper.app`)) throw Error('Missing Electron helper');
  for (const name of helpers) {
    const helper = join(frameworks, name), executable = name.slice(0, -4);
    if (!allowed.includes(executable) || plistValue(helper, 'CFBundleIdentifier') !== `${appIdentifier}.helper` ||
        plistValue(helper, 'CFBundleExecutable') !== executable)
      throw Error('Unexpected Electron helper identity');
    // The role decides the identity by which macOS knows the program, so it does not follow the name.
    result.push({ role: executable.replace(product, 'MuseLens'), path: join(helper, 'Contents/MacOS', executable) });
  }
  return result;
}
const packaged = await packager({
  dir: stage,
  out: join(output, 'package'),
  name: product,
  executableName: product,
  platform: 'darwin',
  arch: 'arm64',
  electronVersion: p.devDependencies.electron,
  appBundleId: appIdentifier,
  appVersion: p.version,
  buildVersion,
  asar: true,
  overwrite: false,
  prune: false,
  tmpdir: output,
  extraResource: [icon],
  download: {
    cacheRoot: join(output, 'electron-cache'),
    checksums: JSON.parse(
      await readFile(join(app, 'node_modules', 'electron', 'checksums.json'), 'utf8'),
    ),
  },
  extendInfo: {
    CFBundleIconFile: 'MuseLens.icns',
    LSMinimumSystemVersion: '14.0',
    // Timers keep their time while another window or desktop is in front.
    NSAppSleepDisabled: true,
    NSRequiresAquaSystemAppearance: false,
    NSLocalNetworkUsageDescription: product + ' connects to your trusted server on the local network to transfer and verify photos.',
  },
  afterCopy: [
    async ({ buildPath, arch }) => {
      if (arch !== 'arm64') throw Error('Apple Silicon package required');
      const processor = join(nativeRoot, 'muselens-processor');
      const bundle = resolve(buildPath, '..', '..', '..');
      const helpers = join(bundle, 'Contents', 'Helpers');
      await mkdir(helpers, { mode: 0o755 });
      await cp(engine, join(helpers, 'muselens-engine'));
      await cp(commands, join(helpers, 'muselens'));
      await cp(captions, join(helpers, 'muselens-captions'));
      await cp(processor, join(helpers, 'muselens-processor'));
      const processingFrameworks = join(bundle, 'Contents', 'Frameworks', 'Processing');
      await mkdir(processingFrameworks, { mode: 0o755 });
      await cp(
        join(nativeRoot, 'runtime', 'libonnxruntime.dylib'),
        join(processingFrameworks, 'libonnxruntime.dylib'),
      );
      await cp(join(shared, 'Resources'), join(bundle, 'Contents', 'Resources', 'processing'), {
        recursive: true,
      });
      // Electron's own notices lie beside the app that the packager makes, not inside it.
      const resources = join(bundle, 'Contents', 'Resources');
      await cp(notices, join(resources, 'THIRD-PARTY-NOTICES.txt'));
      // Everyone who uses the Mac may read them, not only who built the app.
      await chmod(join(resources, 'THIRD-PARTY-NOTICES.txt'), 0o644);
      await cp(join(app, 'node_modules', 'electron', 'dist', 'LICENSES.chromium.html'),
        join(resources, 'LICENSES.chromium.html'));
      await flipFuses(bundle, {
        version: FuseVersion.V1,
        resetAdHocDarwinSignature: false,
        strictlyRequireAllFuses: true,
        [FuseV1Options.RunAsNode]: false,
        // The key would lie in the keychain, and macOS asks the owner for it after every
        // update. See desktop/src/main/upkeep/login-copy.ts.
        [FuseV1Options.EnableCookieEncryption]: false,
        [FuseV1Options.EnableNodeOptionsEnvironmentVariable]: false,
        [FuseV1Options.EnableNodeCliInspectArguments]: false,
        [FuseV1Options.EnableEmbeddedAsarIntegrityValidation]: true,
        [FuseV1Options.OnlyLoadAppFromAsar]: true,
        [FuseV1Options.LoadBrowserProcessSpecificV8Snapshot]: false,
        [FuseV1Options.GrantFileProtocolExtraPrivileges]: false,
        [FuseV1Options.WasmTrapHandlers]: true,
      });
    },
  ],
  afterCopyExtraResources: [
    async ({ buildPath }) => {
      // CFBundleName and helper names come from the same packager product name.
      // Only the display label differs from the preserved main executable name.
      const info = join(buildPath, `${product}.app`, 'Contents', 'Info.plist');
      const bundleName = execFileSync(
        '/usr/bin/plutil',
        ['-extract', 'CFBundleName', 'raw', '-o', '-', info],
        { encoding: 'utf8' },
      ).trim();
      if (bundleName !== product) throw Error('Unexpected packager product identity');
      execFileSync('/usr/bin/plutil', [
        '-replace',
        'CFBundleDisplayName',
        '-string',
        product,
        info,
      ]);
      // Change only LC_UUID bytes before packager signs either thin architecture.
      const bundle = join(buildPath, `${product}.app`);
      for (const executable of await electronExecutables(bundle)) {
        const result = rewriteExecutableIdentity(await readFile(executable.path), appIdentifier, executable.role);
        for (const identity of result.identities) {
          const key = `${executable.role}/${identity.arch}`;
          if (executableIdentity.has(key) || [...executableIdentity.values()].some(item => item.uuid === identity.uuid))
            throw Error('Duplicate executable identity');
          executableIdentity.set(key, identity);
        }
        await writeFile(executable.path, result.bytes);
      }
    },
  ],
  osxSign: {
    identity: signingIdentity,
    identityValidation: false,
    preAutoEntitlements: false,
    preEmbedProvisioningProfile: false,
    strictVerify: true,
    continueOnError: false,
    optionsForFile: () => ({
      entitlements: join(root, 'scripts', 'local-entitlements.plist'),
      ...(signingTimestamp === 'none' ? { timestamp: 'none' } : {}),
    }),
  },
});
// Read-only verification after signing; never reseal a mutation.
if (packaged.length !== 1) throw Error('Expected one packaged application');
for (const directory of packaged) {
  const bundle = join(directory, `${product}.app`);
  const executables = await electronExecutables(bundle);
  const expectedArchitectures = ['arm64'];
  if (executableIdentity.size !== executables.length * expectedArchitectures.length)
    throw Error('Incomplete executable identities');
  for (const executable of executables) {
    const expected = expectedArchitectures.map(arch => executableIdentity.get(`${executable.role}/${arch}`));
    if (expected.some(identity => !identity)) throw Error('Missing executable identity');
    verifyExecutableIdentity(await readFile(executable.path), expected);
  }
  execFileSync('/usr/bin/codesign', ['--verify', '--deep', '--strict', bundle], { stdio: 'inherit' });
  await checkPaths(bundle, output);
}
console.log(
  `${product} ${p.version}/build ${buildVersion} for macOS arm64 (${personal ? 'ad hoc' : 'certificate'}).`,
);
