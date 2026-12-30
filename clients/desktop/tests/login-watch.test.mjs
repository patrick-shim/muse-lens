// The login is on the disk as soon as it changes, so an app that is killed right after it keeps it.
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { test } from 'node:test';
import { watchLogin } from '../out/test/login-watch.mjs';

const settled = () => new Promise((done) => setImmediate(done));
function begin() {
  const told = [];
  const turned = [];
  const cookies = Object.assign(new EventEmitter(), { found: [], written: 0, get: async () => cookies.found, flushStore: async () => void cookies.written++ });
  return { cookies, told, turned, look: watchLogin({ cookies }, (signedIn) => told.push(signedIn), (...news) => turned.push(news)) };
}

test('both parts of a login are written at once, and a logout too', async () => {
  const { cookies, told } = begin();
  cookies.found = [{ value: 'secret' }];
  cookies.emit('changed', {}, { name: 'sessionid' });
  cookies.emit('changed', {}, { name: 'ds_user_id' });
  await settled();
  assert.equal(cookies.written, 2);
  assert.deepEqual(told, [true]);
  cookies.found = [];
  cookies.emit('changed', {}, { name: 'sessionid' }, 'explicit', true);
  await settled();
  assert.equal(cookies.written, 3);
  assert.deepEqual(told, [true, false]);
});

test('other cookies write nothing, and looking tells what is there', async () => {
  const { cookies, told, look } = begin();
  cookies.emit('changed', {}, { name: 'csrftoken' });
  look();
  await settled();
  assert.equal(cookies.written, 0);
  assert.deepEqual(told, [false]);
});

test('the log hears once that a login came or went, and why', async () => {
  const { cookies, turned, look } = begin();
  const change = async (found, cause) => {
    cookies.found = found;
    cookies.emit('changed', {}, { name: 'sessionid', value: 'secret' }, cause, !found.length);
    await settled();
  };
  cookies.found = [{ value: 'secret' }];
  look();
  await settled();
  await change([{ value: 'other secret' }], 'overwrite');
  look();
  await settled();
  await change([], 'expired-overwrite');
  await change([{ value: 'secret' }], 'inserted');
  assert.deepEqual(turned, [[true, 'start'], [false, 'expired-overwrite'], [true, 'inserted']]);
});
