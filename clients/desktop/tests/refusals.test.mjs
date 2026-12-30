// What the owner reads when a request is not taken: the thing that is really in the way.
import assert from 'node:assert/strict';
import test from 'node:test';
import { noScreen, whyNot } from '../out/test/refusals.mjs';

const state = (more = {}) => ({
  connection: { bootstrapSelected: true, phase: 'ready' },
  recovery: { current: null, saved: [] },
  mode: 'one', profiles: [{ username: 'demo_a' }], selectedProfile: 'demo_a', ...more,
});
const words = (code, more) => whyNot(state(more), code)[0];

test('a refusal names what is in the way', () => {
  assert.deepEqual(whyNot(state({ connection: { bootstrapSelected: false, phase: 'setup' } }), 'failed')[1], 'not_connected');
  assert.match(words('configuration', { connection: { bootstrapSelected: true, phase: 'error' } }), /^서버에 닿지 않습니다/);
  assert.match(words('configuration', { connection: { bootstrapSelected: true, phase: 'checking' } }), /연결하는 중/);
  assert.match(words('configuration', { recovery: { current: { disposition: 'cancelled' } } }), /서버에서 취소됐습니다/);
  assert.match(words('configuration', { recovery: { current: { disposition: 'waiting' } } }), /다른 프로필을 먼저/);
  assert.match(words('configuration', { selectedProfile: 'demo_gone' }), /프로필을 다시 골라/);
  assert.match(words('busy'), /몇 초 뒤/);
  assert.match(words('browser_quarantined'), /앱을 다시 열어/);
});

test('what nobody can explain is not blamed on Instagram or the owner', () => {
  for (const code of ['failed', 'protocol', undefined, 'configuration']) assert.match(words(code), /앱에서 생긴 문제/);
});

test('without a screen of the server the owner reads what to do', () => {
  assert.equal(noScreen({ status: 401, body: { code: 'app_not_connected' } })[1], 'not_connected');
  assert.match(noScreen({ status: 401, body: { code: 'invalid_agent_credential' } })[0], /다시 연결해/);
  assert.match(noScreen({ status: 503, body: { code: 'database_unavailable' } })[0], /DB에 닿지 않습니다/);
  assert.match(noScreen({ status: 0, body: { code: 'engine_silent' } })[0], /앱에 문제가/);
  for (const answer of [{ status: 0, body: null }, { status: 502 }]) assert.match(noScreen(answer)[0], /집 네트워크나 VPN/);
});
