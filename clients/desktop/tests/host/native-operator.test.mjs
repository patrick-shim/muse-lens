import assert from 'node:assert/strict';
import { before, test } from 'node:test';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';
import { system } from './system.mjs';

// The actual controller, bundled in memory. No app, files, browser or network.
const root = fileURLToPath(new URL('../../', import.meta.url));
const require = createRequire(import.meta.url);
let ByOwner, Controller, Waiting, emptyState;
const dialog = {};

before(async () => {
  const compiled = await build({
    stdin: {
      contents: `export { Controller } from './controller/controller';
        export { Waiting } from './controller/waiting';
        export { ByOwner } from './controller/by-owner';
        export { emptyState } from './base/contracts';`,
      resolveDir: join(root, 'src/host'),
      sourcefile: 'account-switch-entry.ts',
      loader: 'ts',
    },
    bundle: true,
    write: false,
    platform: 'node',
    format: 'cjs',
    target: 'node24',
    logLevel: 'silent',
    plugins: [
      {
        name: 'isolated-electron',
        setup(plugin) {
          plugin.onResolve({ filter: /^electron$/ }, () => ({ path: 'electron', namespace: 'operator' }));
          plugin.onLoad({ filter: /.*/, namespace: 'operator' }, () => ({
            loader: 'js',
            contents: `export const dialog=globalThis.operatorDialog;
              export const nativeTheme={},powerMonitor={on(){},removeListener(){}},safeStorage={},shell={},session={},screen={};
              export const WebContentsView=class {};`,
          }));
        },
      },
    ],
  });
  assert.equal(compiled.warnings.length, 0);
  globalThis.operatorDialog = dialog;
  const module = { exports: {} };
  new Function('module', 'exports', 'require', compiled.outputFiles[0].text)(module, module.exports, require);
  ({ ByOwner, Controller, Waiting, emptyState } = module.exports);
});

function deferred() {
  let resolve, reject;
  const promise = new Promise((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

function accountSwitchFixture() {
  const host = { isDestroyed: () => false, isMinimized: () => true };
  const owner = Object.assign(Object.create(Controller.prototype), {
    state: emptyState(),
    closing: false,
    task: null,
    engine: { busy: false },
    browser: { quarantined: false },
    telling: { emit() {}, event() {}, close() {} },
    kept: { close() {} },
    diagnostics: { record() {}, close: async () => {} },
    system,
    captions: system.captionDesk(),
  });
  owner.waiting = new Waiting({ state: owner.state });
  owner.byOwner = new ByOwner({
    state: owner.state,
    browser: owner.browser,
    window: host,
    waiting: owner.waiting,
    telling: owner.telling,
    closing: () => owner.closing,
    available: () => owner.available(),
    message: (error) => owner.message(error),
  });
  owner.state.run.phase = 'paused';
  owner.state.connection.phase = 'ready';
  owner.state.recovery.current = { campaign_id: 'fixture-current' };
  owner.state.recovery.saved = [{ campaign_id: 'fixture-saved' }];
  return { host, owner };
}

test('Stop leaves other work of the engine alone when nothing is collected', async () => {
  const { owner } = accountSwitchFixture();
  owner.state.run.phase = 'completed';
  owner.state.connection.phase = 'checking';
  let stops = 0;
  owner.engine = { busy: true, stop: async () => void stops++ };
  assert.equal((await owner.execute({ type: 'stop' })).message, 'No campaign is running');
  assert.deepEqual([stops, owner.state.connection.phase, owner.state.run.phase], [0, 'checking', 'completed']);
  owner.state.run.phase = 'starting';
  assert.match((await owner.execute({ type: 'stop' })).message, /Settling owned work/);
  assert.deepEqual([stops, owner.state.run.phase], [1, 'stopping']);
});

test('Instagram account switch requires confirmation and an idle owner without a cooldown', async () => {
  const f = accountSwitchFixture();
  const { host, owner } = f;
  const previous = JSON.stringify(owner.state);
  const confirmation = deferred();
  const command = { type: 'switch-instagram-account' };
  let switches = 0;
  let dialogs = 0;
  owner.browser.switchInstagramAccount = async () => {
    switches++;
  };
  dialog.showMessageBox = (window, options) => {
    dialogs++;
    assert.equal(window, host);
    assert.equal(options.defaultId, 0);
    assert.equal(options.cancelId, 0);
    return confirmation.promise;
  };
  try {
    owner.waiting.cooldown = { target: null };
    assert.equal((await owner.execute(command)).ok, false);
    assert.equal(dialogs, 0);
    assert.notEqual(owner.waiting.current, null);
    owner.waiting.cooldown = null;

    owner.state.run.phase = 'working';
    assert.equal((await owner.execute(command)).ok, false);
    assert.equal(dialogs, 0);
    owner.state.run.phase = 'paused';

    const cancelled = owner.execute(command);
    assert.equal(owner.busy, true);
    assert.equal((await owner.execute({ type: 'resume' })).ok, false);
    assert.equal((await owner.execute(command)).ok, false);
    assert.equal(dialogs, 1);
    confirmation.resolve({ response: 0 });
    assert.equal((await cancelled).ok, true);
    assert.equal(switches, 0);

    dialog.showMessageBox = async () => ({ response: 1 });
    assert.equal((await owner.execute(command)).ok, true);
    assert.equal(switches, 1);
    assert.equal(owner.busy, false);
    assert.equal(JSON.stringify(owner.state), previous);
  } finally {
    confirmation.resolve({ response: 0 });
    delete dialog.showMessageBox;
  }
});

test(
  'quitting with an open Instagram account dialog prevents a late sign-out',
  { timeout: 20_000 },
  async () => {
    const f = accountSwitchFixture();
    const { owner } = f;
    const confirmation = deferred();
    let switches = 0;
    owner.browser.switchInstagramAccount = async () => {
      switches++;
    };
    owner.engine.stop = async () => {};
    dialog.showMessageBox = () => confirmation.promise;
    try {
      const switching = owner.execute({ type: 'switch-instagram-account' });
      assert.equal(owner.busy, true);
      let closed = false;
      const closing = owner.close().then(() => {
        closed = true;
      });
      await new Promise((resolve) => setImmediate(resolve));
      assert.equal(closed, true, 'Quit must settle without the unanswered confirmation');
      confirmation.resolve({ response: 1 });
      assert.equal((await switching).ok, false);
      await closing;
      assert.equal(switches, 0);
      } finally {
      confirmation.resolve({ response: 0 });
      delete dialog.showMessageBox;
    }
  },
);

test('quitting gives up a page that still opens and keeps what the run knows', async () => {
  const { owner } = accountSwitchFixture();
  const opening = deferred();
  const order = [];
  owner.engine.stop = async () => void order.push('engine');
  owner.browser.leave = () => {
    order.push('leave');
    opening.reject(new Error('The load was stopped'));
  };
  owner.kept.close = () => void order.push('kept');
  owner.diagnostics.close = async () => void order.push('diagnostics');
  owner.browser.navigate = () => opening.promise;
  owner.byOwner.navigate('https://example.test/');
  await owner.close();
  assert.deepEqual(order, ['engine', 'leave', 'kept', 'diagnostics']);
});
