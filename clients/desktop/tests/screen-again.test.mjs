import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ScreenAgain } from '../out/test/screen-again.mjs';

const GONE = { reason: 'crashed', exitCode: 5 };
const settle = () => new Promise((done) => setTimeout(done, 5));

function fixture() {
  const told = [];
  const say = (what) => (...more) => void told.push([what, ...more]);
  const again = new ScreenAgain({
    load: async () => told.push(['load']),
    cover: say('cover'),
    ended: (_gone, opens) => told.push(['ended', opens]),
    back: say('back'),
    givesUp: say('givesUp'),
  }, 0);
  return { again, told };
}

test('a screen that ended is opened again, but not for ever', async () => {
  const { again, told } = fixture();
  for (let i = 0; i < 3; i++) {
    again.gone(GONE, i);
    await settle();
  }
  assert.deepEqual(told.slice(0, 4), [['ended', true], ['cover'], ['load'], ['back']]);
  assert.equal(told.filter(([what]) => what === 'load').length, 3);
  told.length = 0;
  again.gone(GONE, 4);
  await settle();
  assert.deepEqual(told, [['ended', false], ['cover'], ['givesUp']]);
  // The owner opens the window: once more, and only then.
  again.opened();
  again.opened();
  await settle();
  assert.deepEqual(told.slice(3), [['load'], ['back']]);
});

test('an end now and then never adds up, and nothing opens after the close', async () => {
  const { again, told } = fixture();
  for (let i = 0; i < 6; i++) again.gone(GONE, i * 200_000);
  await settle();
  assert.ok(!told.some(([what]) => what === 'givesUp'));
  told.length = 0;
  again.close();
  again.gone(GONE, 0);
  await settle();
  assert.deepEqual(told, []);
});
