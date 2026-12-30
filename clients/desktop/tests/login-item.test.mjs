/** The app begins with the computer, and the owner hears of it when the system does not let it. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { LoginItem } from '../out/test/login-item.mjs';
import { Own } from '../out/test/own.mjs';

/** A system that lets the app begin with it, refuses it, or waits for its owner. */
function computer({ platform = 'darwin', lets = true, status } = {}) {
  const asked = [];
  let on = false;
  const app = {
    setLoginItemSettings: (item) => (asked.push(item), (on = lets && item.openAtLogin)),
    getLoginItemSettings: () => ({ openAtLogin: on, ...(status ? { status } : {}) }),
  };
  const own = new Own();
  const [told, logged] = [[], []];
  const start = () => new LoginItem({ app, platform, own, log: (level, { code, ...fields }) => logged.push([level, fields]), tell: (words) => told.push(words) });
  return { asked, own, told, logged, start };
}

test('it is asked for once, hidden, and what the owner changes in the system stays', () => {
  const { asked, own, told, logged, start } = computer();
  const item = start();
  item.wants(true);
  item.wants(true);
  start().wants(true);
  assert.deepEqual(asked, [{ openAtLogin: true, args: ['--hidden'] }]);
  assert.deepEqual([own.state.atLogin, told, logged], [true, [], [['INFO', { on: true }]]]);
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
