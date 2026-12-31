/** The app begins with the computer, and the owner hears of it when the system does not let it. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { LoginItem } from '../out/test/login-item.mjs';
import { Own } from '../out/test/own.mjs';

/** A system that lets the app begin with it, refuses it, or waits for its owner. */
function computer({ platform = 'darwin', lets = true, status } = {}) {
  const asked = [];
  /** What the system keeps of the app. Windows keeps an entry that its owner switched off. */
  const system = { on: false, items: [], status };
  const app = {
    setLoginItemSettings: (item) => {
      asked.push(item);
      system.on = lets && item.openAtLogin;
      if (platform === 'win32') system.items = system.on ? [{ enabled: true }] : [];
      else if (system.on) system.status = 'enabled';
    },
    getLoginItemSettings: () => ({
      openAtLogin: system.on,
      ...(platform === 'win32' ? { launchItems: system.items } : system.status ? { status: system.status } : {}),
    }),
  };
  const own = new Own();
  const [told, logged] = [[], []];
  const start = () => new LoginItem({ app, platform, own, log: (level, { code, ...fields }) => logged.push([level, fields]), tell: (words) => told.push(words) });
  return { asked, own, told, logged, start, system };
}

test('it is asked for once, hidden, and what the owner changes in the system stays', () => {
  const { asked, own, told, logged, start } = computer();
  const item = start();
  item.wants(true);
  item.wants(true);
  start().wants(true);
  assert.deepEqual(asked, [{ openAtLogin: true, args: ['--hidden'] }]);
  assert.deepEqual([own.state.atLogin, told, logged], [true, [], [['INFO', { on: true, status: 'enabled' }]]]);
  item.wants(false);
  assert.equal(own.state.atLogin, false);
  assert.equal(asked.length, 2);
});

test('a system that refuses is asked again by the next start only, and the owner is told where to allow it', () => {
  for (const [platform, words] of [['darwin', /로그인 항목/], ['win32', /시작 프로그램/]]) {
    const { asked, own, told, logged, start } = computer({ platform, lets: false });
    const item = start();
    for (let i = 0; i < 3; i++) item.wants(true);
    assert.deepEqual([asked.length, own.state.atLogin, logged], [1, undefined, [['WARN', { on: true }]]]);
    assert.match(told.join(), words);
    start().wants(true);
    assert.equal(asked.length, 2);
  }
});

test('a Mac that waits for its owner is not asked at every start', () => {
  const { asked, told, start } = computer({ lets: false, status: 'requires-approval' });
  start().wants(true);
  start().wants(true);
  assert.deepEqual([asked.length, told.length], [1, 1]);
});

test('an entry that the system lost is made again by the next start, once', () => {
  for (const [platform, gone] of [['win32', { on: false, items: [] }], ['darwin', { on: false, status: 'not-found' }]]) {
    const { asked, own, told, logged, start, system } = computer({ platform });
    start().wants(true);
    Object.assign(system, gone);
    const item = start();
    for (let i = 0; i < 3; i++) item.wants(true);
    assert.deepEqual([asked.length, own.state.atLogin, system.on, told], [2, true, true, []], platform);
    assert.equal(logged.at(-1)[1].lost, true);
    start().wants(true);
    assert.equal(asked.length, 2);
  }
});

test('a start that the owner switched off in the system or in the app stays off', () => {
  const byOwner = [
    // Task Manager marks the entry and leaves it. It may also be one of an earlier app with other arguments.
    ['win32', { items: [{ enabled: false }] }],
    ['win32', { on: false, items: [{ enabled: false }] }],
    ['darwin', { on: false, status: 'not-registered' }],
    ['darwin', { on: false, status: 'requires-approval' }],
  ];
  for (const [platform, change] of byOwner) {
    const { asked, start, system } = computer({ platform });
    start().wants(true);
    Object.assign(system, change);
    start().wants(true);
    assert.equal(asked.length, 1, `${platform} ${JSON.stringify(change)}`);
  }
  const { start, system } = computer({ platform: 'win32' });
  start().wants(true);
  start().wants(false);
  start().wants(false);
  assert.deepEqual([system.on, system.items], [false, []]);
});
