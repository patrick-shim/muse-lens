// A release that is cut off at any moment: nobody sees a part of it, and the next attempt puts it
// out whole. GitHub is a small program with its state in one file.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('put-out.sh', import.meta.url));
/**
 * `CUT` is the step at which the power goes: `before` it was done, or `after`. An upload is one
 * step for each file, and one that is cut off leaves a part. `LOST` is a step whose answer is lost.
 */
const GITHUB = `#!${process.execPath}
const { readFileSync, writeFileSync, statSync } = require('node:fs');
const { basename } = require('node:path');
const { CUT, WHEN, LOST, SHORT, STATE } = process.env;
const state = JSON.parse(readFileSync(STATE, 'utf8'));
const save = () => writeFileSync(STATE, JSON.stringify(state));
const die = () => { save(); process.kill(process.ppid, 'SIGKILL'); process.exit(1); };
const step = (work, half) => {
  const cut = state.step++ === Number(CUT);
  if (cut && WHEN === 'before') { half?.(); die(); }
  work();
  if (cut) die();
};
const args = process.argv.slice(2);
const found = (release) => release ?? (console.error('Not Found'), save(), process.exit(1));
if (args[0] === 'api') {
  const method = args.includes('-X') ? args[args.indexOf('-X') + 1] : 'GET';
  const path = args.find((word) => word.startsWith('repos/')).replace(/^repos\\/[^/]+\\/[^/]+\\//, '');
  const id = Number(path.split('/').at(-1));
  if (method === 'DELETE') step(() => { state.releases = state.releases.filter((r) => r.id !== id); });
  else if (method === 'PATCH') {
    const release = found(state.releases.find((r) => r.id === id));
    step(() => { release.draft = false; });
    if (LOST) { save(); process.exit(1); }
  } else if (path.startsWith('releases?')) for (const r of state.releases) r.draft && console.log(r.id);
  else if (path.startsWith('releases/tags/')) found(state.releases.find((r) => !r.draft));
  else for (const a of found(state.releases.find((r) => r.id === id)).assets) console.log(a.name, a.size, a.state);
} else {
  const release = { id: ++state.last, draft: args.includes('--draft'), assets: [] };
  step(() => state.releases.push(release));
  for (const file of args.slice(args.indexOf('--draft') + 1)) {
    const asset = { name: basename(file), size: statSync(file).size - (SHORT ? 1 : 0), state: 'uploaded' };
    step(() => release.assets.push(asset), () => release.assets.push({ ...asset, size: 1, state: 'starter' }));
  }
}
save();
`;

function place(t) {
  const folder = mkdtempSync(join(tmpdir(), 'put-out-'));
  t.after(() => rmSync(folder, { recursive: true }));
  writeFileSync(join(folder, 'gh'), GITHUB, { mode: 0o700 });
  const files = ['server.tar', 'app.dmg', 'manifest.json', 'manifest.sig'].map((name, i) => {
    writeFileSync(join(folder, name), 'x'.repeat(10 + i));
    return join(folder, name);
  });
  const kept = join(folder, 'state');
  writeFileSync(kept, JSON.stringify({ step: 0, last: 0, releases: [] }));
  const read = () => JSON.parse(readFileSync(kept, 'utf8'));
  return {
    out: () => read().releases.filter((r) => !r.draft).map((r) => r.assets.map((a) => `${a.name} ${a.size} ${a.state}`)),
    count: () => read().releases.length,
    change: (edit) => { const state = read(); edit(state); writeFileSync(kept, JSON.stringify(state)); },
    run: (env = {}) => {
      const { status, stderr } = spawnSync('bash', [script, 'some/where', '1.0', 'abc', 'Title', files[2], ...files], {
        encoding: 'utf8', env: { ...process.env, GITHUB_ACTIONS: '', PATH: `${folder}:${process.env.PATH}`, STATE: kept, ...env },
      });
      return status === 0 ? 'ok' : stderr;
    },
  };
}
const WHOLE = ['server.tar 10 uploaded', 'app.dmg 11 uploaded', 'manifest.json 12 uploaded', 'manifest.sig 13 uploaded'];

test('nobody finds a part of a release that was cut off, and the next attempt puts it out', (t) => {
  // The draft, its four files, and the step that shows it to everybody.
  for (let cut = 0; cut < 6; cut++)
    for (const when of ['before', 'after']) {
      const at = place(t);
      assert.notEqual(at.run({ CUT: String(cut), WHEN: when }), 'ok');
      const shown = cut === 5 && when === 'after';
      assert.deepEqual(at.out(), shown ? [WHOLE] : [], `${when} step ${cut}`);
      if (shown) assert.match(at.run(), /is out already/);
      else assert.equal(at.run(), 'ok');
      assert.deepEqual([at.out(), at.count()], [[WHOLE], 1], `${when} step ${cut}`);
    }
});

test('files that did not arrive whole stay hidden', (t) => {
  const at = place(t);
  assert.match(at.run({ SHORT: 'yes' }), /Nothing is published/);
  assert.deepEqual(at.out(), []);
  assert.equal(at.run(), 'ok');
  assert.deepEqual(at.out(), [WHOLE]);
});

test('a lost answer is no failure, and what is out never changes', (t) => {
  const at = place(t);
  assert.equal(at.run({ LOST: 'yes' }), 'ok');
  assert.deepEqual(at.out(), [WHOLE]);
  assert.match(at.run(), /What is out never changes/);
});
