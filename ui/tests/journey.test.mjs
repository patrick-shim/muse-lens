// How the photos of the pipeline travel, as numbers.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const { outputFiles } = await build({ entryPoints: [fileURLToPath(new URL('../src/parts/journey.ts', import.meta.url))], bundle: true, format: 'esm', write: false });
const { STEP, lasts, passes, placeAfter, travel, wayOf } = await import(`data:text/javascript;base64,${Buffer.from(outputFiles[0].text).toString('base64')}`);

const MOST = 580;
/** What the program tells at which time, and the speeds that come of it. */
function follow(news) {
  let moves = { places: [0], speeds: [0] };
  let begun = 0;
  const speeds = [];
  news.forEach(([time, to], i) => {
    const { at, speed } = placeAfter(moves, time - begun);
    moves = travel(at, speed, to, MOST);
    begun = time;
    const until = Math.min(news[i + 1]?.[0] ?? Infinity, time + lasts(moves));
    for (let t = time; t < until; t += STEP) speeds.push(placeAfter(moves, t - time).speed);
  });
  return { speeds, end: moves.places.at(-1) };
}

test('a photo keeps its speed when it hears of the next stage', () => {
  for (const [name, news] of Object.entries({
    usual: [[0, 0], [700, 290], [1600, 600], [2800, 880], [3700, 1140]],
    'all at once': [[0, 290], [150, 600], [250, 880], [260, 1140]],
    slow: [[0, 290], [9000, 600]],
    back: [[0, 300], [500, 260]],
  })) {
    const { speeds, end } = follow(news);
    assert.equal(end, news.at(-1)[1], name);
    assert.ok(Math.max(...speeds) <= MOST, name);
    const jump = Math.max(...speeds.slice(1).map((speed, i) => Math.abs(speed - speeds[i])));
    assert.ok(jump < MOST / 8, `${name}: ${jump} within one picture`);
  }
  // Between two usual stages it does not stop.
  const { speeds } = follow([[0, 290], [900, 600], [2100, 880], [3000, 1140]]);
  const moving = speeds.slice(Math.round(500 / STEP), Math.round(3000 / STEP));
  assert.ok(Math.min(...moving) > 80, `${Math.min(...moving)}`);
});

test('it is known when a photo comes to a stage', () => {
  const moves = travel(0, 0, 500, MOST);
  const time = passes(moves, 250);
  assert.ok(Math.abs(placeAfter(moves, time).at - 250) < 0.5);
  assert.equal(passes(moves, 600), undefined);
  assert.equal(passes(moves, 500), lasts(moves));
});

test('the way out of the page runs into the ribbon without a corner', () => {
  const y = (x) => 172 + Math.sin(x / 250) * 30;
  const way = wayOf({ from: { x: 220, y: 560 }, size: 2.4, joins: 190, y, lean: () => 3 });
  const first = way.pose(way.from);
  assert.deepEqual([first.x, first.y, first.size], [220, 560, 2.4]);
  const [before, at, after] = [-2, 0, 2].map(way.pose);
  assert.ok(Math.abs(at.y - y(190)) < 0.5 && at.size === 1);
  const angle = (a, b) => Math.atan2(b.y - a.y, b.x - a.x);
  assert.ok(Math.abs(angle(before, at) - angle(at, after)) < 0.15);
  let last = first;
  for (let place = way.from; place <= 0; place += 5) {
    const pose = way.pose(place);
    assert.ok(Math.hypot(pose.x - last.x, pose.y - last.y) < 7, `a gap at ${place}`);
    last = pose;
  }
});
