import { test } from 'node:test';
import assert from 'node:assert/strict';
import { historyDays, problemsOf } from '../out/test/history.mjs';

const line = (at, tone = 'ok') => ({ at, tone, text: `${at}` });
const day = (at) => `day ${Math.floor(at / 100)}`;

test('usual lines are folded after the newest, and a problem never is', () => {
  const history = [...Array(20)].map((_, i) => line(199 - i, i === 14 ? 'warn' : 'ok'));
  const [only, ...rest] = historyDays(history, day);
  assert.equal(rest.length, 0);
  assert.deepEqual(only.parts.slice(0, 8), history.slice(0, 8).map((l) => ({ line: l })));
  assert.deepEqual(only.parts.slice(8), [{ usual: history.slice(8, 14) }, { line: history[14] }, { usual: history.slice(15) }]);
  assert.deepEqual(problemsOf(history), [history[14]]);
});

test('no line is lost or changes its place, and days stay apart', () => {
  const history = [...Array(60)].map((_, i) => line(330 - i * 3, i % 7 === 0 ? 'bad' : 'ok'));
  const days = historyDays(history, day);
  assert.deepEqual(days.map((d) => d.day), ['day 3', 'day 2', 'day 1']);
  assert.deepEqual(days.flatMap((d) => d.parts.flatMap((p) => ('line' in p ? [p.line] : p.usual))), history);
  assert.ok(days.every((d) => d.parts.every((p) => 'line' in p || p.usual.every((l) => day(l.at) === d.day))));
  assert.deepEqual(historyDays([], day), []);
});
