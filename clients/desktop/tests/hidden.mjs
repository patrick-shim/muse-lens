// A 200 post profile is collected with the window visible, minimized, covered and hidden:
// the same posts, and at most 20 percent slower than visible. `node tests/hidden.mjs`.
// On a Mac also from another desktop. A locked screen and sleep need a person at a real Mac or PC.
//
// A system draws a window that is out of sight seldom or never, and this page waits for a frame
// before it shows more. So the host works in a page that is drawn without the window (LonePage).
// That page has to be the same one to Instagram: its size and sharpness, by which it picks its
// photos, and the screen of the computer.
import '../../../ui/tests/korean.mjs';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { build } from 'esbuild';
import { electron, maySeeWindows, quiet } from './fixtures/electron.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
const work = await mkdtemp(join(tmpdir(), 'muselens-hidden-'));
try {
  const bundle = join(work, 'host.mjs');
  await build({
    entryPoints: [join(root, 'src/host/browser/browser.ts')],
    outfile: bundle,
    bundle: true,
    platform: 'node',
    format: 'esm',
    target: 'node24',
    external: ['electron'],
    logLevel: 'warning',
  });
  const result = join(work, 'result.json');
  const run = spawnSync(
    electron,
    [
      ...quiet,
      ...(process.platform === 'linux' ? ['--no-sandbox'] : []),
      `--user-data-dir=${join(work, 'data')}`,
      join(root, 'tests/hidden/collect.mjs'),
    ],
    {
      stdio: 'inherit',
      timeout: 600_000,
      env: { ...process.env, MUSELENS_COVERS: maySeeWindows ? '1' : '', MUSELENS_HOST_BUNDLE: pathToFileURL(bundle).href, MUSELENS_HIDDEN_RESULT: result },
    },
  );
  const { results, error } = JSON.parse(await readFile(result, 'utf8'));
  assert.equal(error, undefined);
  assert.equal(run.status, 0);
  const [visible, ...others] = results;
  for (const { name, away, posts, milliseconds } of results) {
    console.log(`${name}: ${posts.length} posts in ${milliseconds} ms ${JSON.stringify(away)}`);
  }
  // At 200 percent many screens are smaller than the window, and the system puts it somewhere else and cuts it.
  const { screen: [wide, high] } = JSON.parse(JSON.parse(visible.knows.atWork)[0]);
  const small = wide < 1100 || high < 860;
  if (small) console.log(`The screen has only ${wide} by ${high} at this scale: places and sizes are not compared with the window.`);
  // One that fails must not hide what the others tell.
  const failures = [];
  const check = (what, look) => {
    try {
      look();
    } catch (error) {
      failures.push(what);
      console.error(`${what}: ${error.message}`);
    }
  };
  check('the window goes out of sight', () => {
    assert.equal(visible.posts.length, 200);
    // A window that did not go out of sight would prove nothing.
    const away = Object.fromEntries(results.map((r) => [r.name, r.away]));
    assert.equal(away.minimized.minimized, true, 'the window was not minimized');
    assert.equal(away.started_minimized.minimized, true, 'the window did not start minimized');
    assert.ok(!away.hidden.shown && !away.never_shown.shown, 'the window was not put away');
  });
  check('the same page as in the window', () => {
    // The window manager moves a window by some dots after it is drawn, and a frame takes up to 45 of them. No more is allowed.
    const same = (one, other, why) => {
      const [{ place, window: _own, ...page }, { place: placed, window: whole, ...wanted }] = [one, other].map((told) => JSON.parse(JSON.parse(told)[0]));
      if (small) page.size = wanted.size;
      assert.deepEqual([page, JSON.parse(one)[1]], [wanted, JSON.parse(other)[1]], why);
      // Without a screen, as in a remote session that was cut off, Windows tells the page in the window nothing of its place.
      if (small || whole.every((dots) => dots === 0)) return;
      place.forEach((dots, i) => assert.ok(Math.abs(dots - placed[i]) <= 60, `${why}: at ${place}, and in the window at ${placed}`));
    };
    for (const { name, knows } of results)
      for (const [when, told] of Object.entries(knows))
        if (told && when !== 'inWindow') same(told, visible.knows.inWindow, `${name}, ${when}: another page than in the window`);
  });
  check('what Instagram is told', () => {
    // Instagram is told of the page as it is, and no other cookie is touched.
    for (const { name, notes, cookies, knows } of results) {
      const { sharp, size: [width, height] } = JSON.parse(JSON.parse(knows.atWork)[0]);
      const told = Object.fromEntries(cookies.map((cookie) => [cookie.name, cookie]));
      assert.deepEqual(
        [cookies.length, told.dpr.value, told.wd.value, told.sessionid.value],
        [3, String(sharp), `${width}x${height}`, 'secret'],
        name,
      );
      for (const { domain, secure, sameSite, session } of cookies) assert.deepEqual([domain, secure, sameSite, session], ['.instagram.com', true, 'lax', false], name);
      assert.equal(notes[0], `Instagram would have been told of another screen: dpr was 0.5 and is ${sharp}; wd was 469x420 and is ${width}x${height}.`);
      assert.ok(notes.every((note) => !note.includes('secret')));
    }
  });
  check('the largest photo', () => {
    // The largest photo that the page has anywhere is taken. The page is as sharp as the screen,
    // however small the owner sees it.
    const { sharp } = visible.photos[0].told.offer;
    for (const { code, told, shown } of visible.photos) {
      const [listed, data, original] = code === 'PhotoInList' ? [[1440, 320, 640, 1080], [], 0] : [[640, 1080], [3024, 1080], 3024];
      const width = Math.max(...listed, ...data);
      const why = `${code}, shown as ${shown}: ${JSON.stringify(told)}`;
      assert.deepEqual([told.url, told.width], [`https://scontent.cdninstagram.com/v/1_n.jpg?stp=a,b_p${width}`, width], why);
      assert.deepEqual([told.offer.listed, told.offer.data.sort((a, b) => b - a), told.offer.original, told.offer.sharp, told.offer.why], [listed, data, original, sharp, undefined], why);
    }
  });
  check('writing in the page', () => {
    assert.deepEqual([visible.written.inside, visible.written.text], [true, '한글 kim1'], 'the owner cannot write in the page');
  });
  check('the size of the page', () => {
    // To a dot, also at an odd size and place, where Windows makes the window itself a dot larger.
    // At 125 percent a size may be no whole number of dots of the screen, and the page is one larger.
    const { sharp } = JSON.parse(JSON.parse(visible.knows.atWork)[0]);
    const near = (dots, wanted, why) => assert.ok(dots >= wanted && dots <= wanted + (Number.isInteger(sharp) ? 0 : 1), why);
    assert.ok(visible.watched.length >= (small ? 1 : 4), 'the page was not tried in its sizes');
    for (const { width, height, zoom, tall, page } of visible.watched) {
      const scale = Math.min(1, Math.max(0.4, width / 938));
      const why = `${width} by ${height} at ${scale}: the page has ${page} by ${tall}`;
      assert.equal(zoom, 1);
      // A small place, or one that is partly out of sight, takes nothing from the height that a post needs.
      near(tall, Math.max(720, Math.round(height / scale)), why);
      near(page, Math.round(width / scale) + (width / scale + 72 < 768 ? 0 : 72), why);
    }
  });
  check('the posts of every window', () => {
    for (const other of others) {
      assert.deepEqual(other.posts, visible.posts, `${other.name}: posts differ`);
      assert.ok(other.milliseconds <= visible.milliseconds * 1.2, `${other.name}: more than 20 percent slower`);
    }
  });
  assert.deepEqual(failures, []);
  console.log('hidden collection: ok');
} finally {
  await rm(work, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
}
