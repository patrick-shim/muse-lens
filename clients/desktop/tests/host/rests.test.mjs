/** Whatever happens to the app, the server or the page during a rest, the work goes on by itself after it. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { app, chance, everyProfile, HAPPENS, hour, job, paused } from './pace-world.mjs';

const RESTS = ['pace_limit', 'pace_rest', 'app_update'];

test('work goes on after its rests, whatever happens in them and in whatever order', async (t) => {
  const seeds = Number(process.env['MUSELENS_TEST_SEEDS'] ?? 25);
  for (let seed = 1; seed <= seeds; seed++) {
    const below = chance(seed);
    const pick = (from) => from[below(from.length)];
    const current = pick([job, everyProfile]);
    const rest = () => {
      const seconds = pick([900, 1_234, 60, 1, 0]);
      return current === job && below(4) === 0
        ? paused('pace_slow_down', seconds, { rate_limit_browser_response: 1 })
        : paused(pick(RESTS), seconds);
    };
    const files = new Map();
    let a = app(t, { current, files, results: [...Array.from({ length: 1 + below(3) }, rest), null] });
    const happened = [];
    await a.open();
    await a.resume();
    for (let i = 0; i < 6; i++) {
      const what = pick(Object.keys(HAPPENS));
      happened.push(what);
      await HAPPENS[what](a, below);
      if (what === 'close' || what === 'kill') {
        a.time.ends();
        const { current, results, offline } = a.state;
        a = app(t, { current, files, results });
        a.state.offline = offline;
        await a.open();
      }
      await a.time.idle();
      if (below(2)) await a.time.advance(below(400) * 1_000);
    }
    Object.assign(a.state, { offline: false, dies: 0 });
    await a.time.advance(2 * hour);
    await a.settle();
    const { phase, message } = a.controller.state.run;
    assert.deepEqual(a.state.results, [], `seed ${seed}: ${phase}, ${message} After ${happened.join(', ')}`);
    await a.controller.close();
    a.time.ends();
  }
});
