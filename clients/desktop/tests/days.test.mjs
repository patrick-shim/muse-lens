// The app stays open for weeks. What it keeps of the work, in memory and on the disk, has to
// stay the same however many photos went through.
import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import v8 from 'node:v8';
import vm from 'node:vm';
import { Collections } from '../out/test/collections.mjs';
import { Dropped } from '../out/test/dropped.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Judged } from '../out/test/judged.mjs';
import { Own } from '../out/test/own.mjs';
import { Pictures } from '../out/test/pictures.mjs';
import { state } from './fixtures/host-state.mjs';

v8.setFlagsFromString('--expose-gc');
const collect = vm.runInNewContext('gc');
const heap = async () => {
  await new Promise((done) => setImmediate(done));
  collect();
  return process.memoryUsage().heapUsed / 1024 / 1024;
};

test('weeks of photos leave the memory and the disk as they were', async (t) => {
  const home = mkdtempSync(join(tmpdir(), 'days-'));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const place = (name) => join(home, name);
  const backend = new EngineBackend({
    own: new Own(place('own.json')),
    collections: new Collections(place('collections.json')),
    pictures: new Pictures(place('recent')),
    judged: new Judged(place('judged')),
    dropped: new Dropped(place('dropped')),
  });
  t.after(() => backend.close());
  let now = state();
  backend.host = { setHandsOn() {}, controller: { busy: false, get state() { return now; }, async execute() { return { ok: true, message: '' }; } } };
  const publish = (next) => backend.publish((now = next));
  let seen = 0;
  backend.subscribe(() => seen++);
  const profiles = ['demo_haru', 'demo_mina', 'demo_jiwoo'];
  const picture = Buffer.alloc(3_000, 7).toString('base64');
  let photo = 0;
  const day = (photos) => {
    const profile = profiles[Math.floor(photo / photos) % profiles.length];
    for (let i = 0; i < photos; i++) {
      const n = photo++;
      const progress = { profile, folder: profile, phase: 'posts', scope_total: photos, posts_processed: i, history_terminal: 0, discovered: photos, coverage_closed: false, human: i, uncertain: 0, non_human: 0, saved: i, filtered: 0, pending: 0, failed: 0 };
      if (i % 10 === 0) publish(state({ run: { phase: 'working', startedAt: new Date().toISOString(), progress }, recovery: { current: { profile_username: profile, campaign_id: String(Math.floor(n / photos)), job_id: 'j', disposition: 'resumable' }, saved: [], canSave: false } }));
      const news = { post: `p${n}`, slide: 1, posted: null, person: null, outline: null, picture: null, sha256: null };
      backend.live.photo({ ...news, step: 'downloading', picture });
      if (n % 4 === 0) backend.live.photo({ ...news, step: 'no_person', person: 0.01 });
      else {
        backend.live.photo({ ...news, step: 'comparing', person: 0.9 });
        backend.live.photo({ ...news, step: 'sent', sha256: n.toString(16).padStart(64, '0') });
      }
    }
    publish(state({ run: { phase: 'completed', message: 'done', progress: null } }));
  };
  const kept = () => {
    const files = readdirSync(home, { recursive: true }).map((name) => statSync(join(home, name))).filter((one) => one.isFile());
    return { files: files.length, bytes: files.reduce((sum, { size }) => sum + size, 0) };
  };
  // Until everything that has a limit is full.
  for (let i = 0; i < 40; i++) day(100);
  const [before, held] = [await heap(), kept()];
  for (let i = 0; i < 80; i++) day(100);
  const [after, left] = [await heap(), kept()];
  t.diagnostic(JSON.stringify({ photos: photo, seen, before, after, held, left }));
  assert.ok(after - before < 1, `${before} MiB became ${after}`);
  assert.ok(left.files <= held.files + 2 && left.bytes < held.bytes * 1.1, JSON.stringify({ held, left }));
});
