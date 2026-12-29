import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { execFileSync } from 'node:child_process';
import { chmod, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID } from 'node:crypto';
import { build } from 'esbuild';
import { files as plain } from './system.mjs';

// The settings of the app before Electron are read by programs that only macOS has. Elsewhere
// `plutil` is played below, so that the rest of this is tested on every computer.
const mac = process.platform === 'darwin';
const sourceRoot = fileURLToPath(new URL('../../', import.meta.url));
const stubKey = `muselens-preferences-test-${randomUUID()}`;
const keys = ['bootstrapPath', 'selectedServerProfile'];
const tools = { fixture: '', missing: false, calls: [], plutil: mac ? undefined : played };
/** What `plutil` answers to the three questions of the app about one of the fixtures here. */
function played([ask, key, ...rest], input) {
  if (ask === '-lint') return Buffer.alloc(0);
  const top = String(input).replace(/<plist[^>]*><dict>/, '').replace(/<dict>.*?<\/dict>/gs, '<dictionary/>');
  const [, tag, text] = new RegExp(`<key>${key}</key><(\\w+)/?>([^<]*)`).exec(top) ?? [];
  if (!tag) throw Object.assign(new Error('No such key'), { status: 1 });
  if (ask === '-type') return Buffer.from(`${/true|false/.test(tag) ? 'bool' : tag}\n`);
  assert.deepEqual([ask, ...rest], ['-extract', 'raw', '-expect', tag, '-n', '-o', '-', '-']);
  return Buffer.from(text.replaceAll('&lt;', '<').replaceAll('&gt;', '>').replaceAll('&amp;', '&'));
}
let harness, Storage, files, earlierSettings;
const xml = (value) =>
  String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');
const entry = (key, value) => `<key>${key}</key>${value}`;
const opaque = `${entry('opaqueWindowState', '<data>AAECAwQFBgcICQ==</data>')}${entry('lastOpened', '<date>2026-11-03T01:02:03Z</date>')}`;
const plist = (entries) => `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>${opaque}${entries}</dict></plist>\n`;

before(async () => {
  const parent = process.env['MUSELENS_PREFERENCES_TEST_ROOT'] ?? homedir();
  if (process.env['MUSELENS_PREFERENCES_TEST_ROOT'])
    await mkdir(parent, { recursive: true, mode: 0o700 });
  harness = await realpath(await mkdtemp(join(parent, 'muselens-preferences-test-')));
  await chmod(harness, 0o700);
  globalThis[Symbol.for(stubKey)] = tools;
  const outfile = join(harness, 'storage.bundle.mjs');
  const compiled = await build({
    stdin: {
      contents: "export { Storage } from './base/storage'; export { files, earlierSettings } from './mac/files';",
      resolveDir: join(sourceRoot, 'src/host'),
      loader: 'ts',
    },
    outfile,
    bundle: true,
    platform: 'node',
    format: 'esm',
    target: 'node24',
    logLevel: 'silent',
    plugins: [
      {
        name: 'fixture-defaults-export-only',
        setup(plugin) {
          plugin.onResolve({ filter: /^node:child_process$/ }, (args) =>
            args.namespace === 'preferences-tool-stub'
              ? { path: 'node:child_process', external: true }
              : { path: 'defaults-export', namespace: 'preferences-tool-stub' },
          );
          plugin.onLoad({ filter: /.*/, namespace: 'preferences-tool-stub' }, () => ({
            loader: 'js',
            contents: `
        import { execFileSync as nativeExec } from 'node:child_process';
        import { readFileSync } from 'node:fs';
        const tools = globalThis[Symbol.for(${JSON.stringify(stubKey)})];
        export function execFileSync(command, args, options) {
          tools.calls.push({ command, args: [...args] });
          if (command === '/usr/bin/defaults') {
            if (args.join('\\0') !== ['export', 'kr.co.neostation.InstagramScrapper', '-'].join('\\0')) throw new Error('Unexpected defaults operation');
            if (tools.missing) throw Object.assign(new Error('Fixture domain absent'), { status: 1 });
            return readFileSync(tools.fixture);
          }
          if (command !== '/usr/bin/plutil') throw new Error('Unexpected preference tool');
          return tools.plutil ? tools.plutil(args, options.input) : nativeExec(command, args, options);
        }
      `,
          }));
        },
      },
    ],
  });
  assert.equal(compiled.warnings.length, 0);
  ({ Storage, files, earlierSettings } = await import(pathToFileURL(outfile).href));
  // Windows has no owner and rights in the mode of a file, which the ones of the Mac look at.
  if (process.platform === 'win32') files = plain;
});

after(async () => {
  delete globalThis[Symbol.for(stubKey)];
  if (harness) {
    await rm(harness, { recursive: true, force: false });
    await assert.rejects(readFile(join(harness, 'storage.bundle.mjs')), { code: 'ENOENT' });
  }
});

async function fixture(entries) {
  const root = await realpath(await mkdtemp(join(harness, 'fixture-')));
  await chmod(root, 0o700);
  const original = Buffer.from(plist(typeof entries === 'function' ? entries(root) : entries));
  const originalPath = join(root, 'original-defaults.plist');
  await writeFile(originalPath, original, { mode: 0o600 });
  tools.fixture = originalPath;
  tools.missing = false;
  tools.calls.length = 0;
  const storage = new Storage(join(root, 'state'), files, earlierSettings);
  return {
    root,
    storage,
    original,
    originalPath,
    async preserved() {
      assert.deepEqual(await readFile(originalPath), original);
    },
    async close() {
      await rm(root, { recursive: true, force: false });
      await assert.rejects(readFile(originalPath), { code: 'ENOENT' });
    },
  };
}

function supportedToolsOnly() {
  assert.equal(tools.calls.filter((call) => call.command === '/usr/bin/defaults').length, 1);
  assert.equal(
    tools.calls.some((call) => call.args.includes('-convert')),
    false,
  );
  const typed = tools.calls.filter((call) => call.args[0] === '-type');
  assert.deepEqual(
    typed.map((call) => call.args[1]),
    keys,
  );
  for (const call of tools.calls.filter((call) => call.args[0] === '-extract'))
    assert.equal(keys.includes(call.args[1]), true);
}

test('valid opaque data/date defaults preserve typed scalar preferences including false', async () => {
  const f = await fixture(
    (root) =>
      entry(
        'bootstrapPath',
        `<string>${xml(join(root, 'Enrollment & Preserve', 'bootstrap.toml'))}</string>`,
      ) +
      entry('humanAnalysisEnabled', '<false/>') +
      entry('selectedServerProfile', '<string>fixture_profile</string>'),
  );
  try {
    if (mac) assert.throws(() =>
      execFileSync('/usr/bin/plutil', ['-convert', 'json', '-o', '-', f.originalPath], {
        stdio: ['ignore', 'ignore', 'ignore'],
      }),
    );
    const loaded = f.storage.load();
    assert.deepEqual(loaded.settings, {
      extensiveTracing: false,
    });
    assert.equal(loaded.selectedProfile, 'fixture_profile');
    assert.equal(loaded.bootstrap, join(f.root, 'Enrollment & Preserve', 'bootstrap.toml'));
    supportedToolsOnly();
    await f.preserved();
    assert.equal(
      existsSync(f.storage.preferencesPath),
      false,
      'Loading must not create replacement preferences',
    );
  } finally {
    await f.close();
  }
});

test('missing top-level preference keys keep defaults without reading nested or opaque values', async () => {
  const f = await fixture(
    entry('unrelatedState', '<dict><key>humanAnalysisEnabled</key><false/></dict>'),
  );
  try {
    assert.deepEqual(f.storage.load(), {
      settings: {
        extensiveTracing: false,
      },
      selectedProfile: '',
      everybody: false,
      bootstrap: f.storage.bootstrapDefault,
    });
    supportedToolsOnly();
    assert.equal(
      tools.calls.some((call) => call.args[0] === '-extract'),
      false,
    );
    await f.preserved();
  } finally {
    await f.close();
  }
});

test('protected host settings override legacy scalars and both original sources stay byte-identical', async () => {
  const f = await fixture(
    entry('bootstrapPath', '<integer>42</integer>') +
      entry('humanAnalysisEnabled', '<false/>') +
      entry('selectedServerProfile', '<string>legacy_profile</string>'),
  );
  try {
    const bootstrap = join(f.root, 'host-bootstrap.toml');
    const hostBytes = Buffer.from(
      JSON.stringify(
        {
          humanAnalysisEnabled: true,
          selectedServerProfile: 'host_profile',
          bootstrapPath: bootstrap,
        },
        null,
        2,
      ) + '\n',
    );
    await writeFile(f.storage.preferencesPath, hostBytes, { mode: 0o600 });
    assert.deepEqual(f.storage.load(), {
      settings: {
        extensiveTracing: false,
      },
      selectedProfile: 'host_profile',
      everybody: false,
      bootstrap,
    });
    assert.deepEqual(await readFile(f.storage.preferencesPath), hostBytes);
    supportedToolsOnly();
    await f.preserved();
  } finally {
    await f.close();
  }
});

test('legacy scalar types are checked without coercing false strings or invalid bootstrap values', async () => {
  const f = await fixture(
    entry('humanAnalysisEnabled', '<string>false</string>') +
      entry('selectedServerProfile', '<data>AAECAw==</data>'),
  );
  try {
    assert.deepEqual(f.storage.load(), {
      settings: {
        extensiveTracing: false,
      },
      selectedProfile: '',
      everybody: false,
      bootstrap: f.storage.bootstrapDefault,
    });
    supportedToolsOnly();
    await f.preserved();
  } finally {
    await f.close();
  }
  const invalid = await fixture(entry('bootstrapPath', '<integer>42</integer>'));
  try {
    assert.throws(
      () => invalid.storage.load(),
      (error) => error.code === 'configuration',
    );
    await invalid.preserved();
  } finally {
    await invalid.close();
  }
});

test('absent legacy domain and isolated storage retain ordinary first-launch defaults', async () => {
  const f = await fixture('');
  try {
    tools.missing = true;
    assert.equal(Object.hasOwn(f.storage.load().settings, 'humanAnalysis'), false);
    assert.equal(tools.calls.length, 1);
    // An app started with a folder of its own works as ever, but asks nothing of the installed one.
    const isolated = new Storage(join(f.root, 'isolated'), files);
    tools.calls.length = 0;
    assert.equal(isolated.load().bootstrap, isolated.bootstrapDefault);
    assert.equal(tools.calls.length, 0);
    await f.preserved();
  } finally {
    await f.close();
  }
});

test('extensive tracing defaults off and persists without changing existing preferences', async () => {
  const f = await fixture(
    entry('humanAnalysisEnabled', '<false/>') +
      entry('selectedServerProfile', '<string>fixture_profile</string>'),
  );
  try {
    const original = f.storage.load();
    assert.equal(original.settings.extensiveTracing, false);
    assert.equal(Object.hasOwn(original.settings, 'humanAnalysis'), false);
    const enabled = {
      ...original,
      settings: { ...original.settings, extensiveTracing: true },
    };
    f.storage.save(enabled);
    assert.deepEqual(f.storage.load(), enabled);
    const disabled = {
      ...original,
      settings: { ...original.settings, extensiveTracing: false },
    };
    f.storage.save(disabled);
    assert.deepEqual(f.storage.load(), disabled);
    const malformed = JSON.parse(await readFile(f.storage.preferencesPath, 'utf8'));
    malformed.extensiveTracing = 'true';
    await writeFile(f.storage.preferencesPath, JSON.stringify(malformed), { mode: 0o600 });
    assert.deepEqual(f.storage.load(), disabled, 'Tracing must never coerce a stored string on');
    await f.preserved();
  } finally {
    await f.close();
  }
});
