// The whole app with a server that draws: whatever comes between two visits, a profile whose turn is
// over is never collected whole, and the next one is not forgotten.
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, test } from 'node:test';
import { sim, sleep } from './fixtures/drawing.mjs';

const OLD = { profile_username: null, campaign_id: 'old', job_id: 'jold', disposition: 'resumable' };
const LONG = 15_000;
const run = (app) => app.controller.state.run;
const begun = (log) => log.filter((one) => /^(start|resume)/.test(one));
const visits = (app, name) => app.until(() => run(app).phase === 'working' && app.controller.state.selectedProfile === name && app.controller.state.visit === true, LONG);
/** It collects from the first, as its owner wanted all of them. */
async function collecting(t, parts) {
  const app = sim(parts);
  t.after(() => app.backend.close());
  await sleep(1200);
  assert.ok((await app.backend.command({ type: 'collect' })).ok);
  assert.ok(await visits(app, 'p1'), 'the first visit');
  return app;
}
/** Does `what` once, right after the host carried out the first `type` from now. */
function after(app, type, what) {
  const { execute } = app.controller;
  let done = false;
  app.controller.execute = async function (request) {
    const answer = await execute.call(this, request);
    if (request.type !== type || done) return answer;
    done = true;
    return (await what()) ?? answer;
  };
  return () => done;
}

describe('the server draws for the app', { concurrency: true }, () => {
  test('each visit is followed by the next one, and a rest puts its work aside', async (t) => {
    const app = await collecting(t);
    app.ends();
    assert.ok(await visits(app, 'p2'));
    app.waits();
    app.server.next();
    assert.ok(await visits(app, 'p3'));
    assert.deepEqual(app.controller.state.recovery.saved.map((one) => one.profile_username), ['p2']);
    assert.deepEqual(begun(app.log), ['start:visit', 'start:visit', 'start:visit']);
  });

  test('Collect between two turns begins the next visit, and not all of the last profile', async (t) => {
    const app = await collecting(t);
    app.server.up = false;
    app.ends();
    await sleep(300);
    assert.ok((await app.backend.command({ type: 'pause' })).ok);
    app.server.up = true;
    await sleep(1500);
    assert.equal(begun(app.log).length, 1, 'it began although it is paused');
    assert.ok((await app.backend.command({ type: 'collect' })).ok);
    assert.ok(await visits(app, 'p2'));
    assert.deepEqual(begun(app.log), ['start:visit', 'start:visit']);
  });

  test('Collect right after the draw was turned on takes part in it, without a new start of the app', async (t) => {
    const app = sim();
    t.after(() => app.backend.close());
    app.server.drawn = false;
    await sleep(1200);
    app.server.drawn = true;
    assert.ok((await app.backend.command({ type: 'collect' })).ok);
    assert.ok(await visits(app, 'p1'));
    assert.deepEqual(begun(app.log), ['start:visit']);
  });

  test('a pause while the server is asked whether it draws is not overlooked', async (t) => {
    for (const drawn of [false, true]) {
      const app = sim();
      t.after(() => app.backend.close());
      app.server.drawn = false;
      await sleep(1200);
      app.server.drawn = drawn;
      app.server.answers = () => sleep(300);
      const collects = app.backend.command({ type: 'collect' });
      await app.backend.command({ type: 'pause' });
      await collects;
      await sleep(1500);
      assert.deepEqual(begun(app.log), [], `drawn: ${drawn}`);
    }
  });

  test('Collect while no profile is free begins nothing', async (t) => {
    const app = await collecting(t);
    app.server.names = [];
    app.ends(false);
    await sleep(1500);
    await app.backend.command({ type: 'collect' });
    await sleep(1500);
    assert.deepEqual(begun(app.log), ['start:visit']);
  });

  test('Stop while no profile is free is done, and no visit begins when one is free again', async (t) => {
    const app = await collecting(t);
    const { names } = app.server;
    app.server.names = [];
    app.ends(false);
    await sleep(1500);
    assert.equal((await app.backend.command({ type: 'stop' })).ok, true);
    assert.equal((await app.backend.command({ type: 'stop' })).code, 'nothing_to_do');
    app.server.names = names;
    await sleep(2500);
    assert.deepEqual(begun(app.log), ['start:visit']);
  });

  test('the app is killed after the last work was put aside: the next visit begins when it opens', async (t) => {
    const folder = mkdtempSync(join(tmpdir(), 'muselens-'));
    t.after(() => rmSync(folder, { recursive: true, force: true }));
    const ownPath = join(folder, 'own.json');
    const app = await collecting(t, { ownPath });
    let host, kept;
    const killed = after(app, 'save-current', () => {
      [host, kept] = [structuredClone(app.controller.state), readFileSync(ownPath, 'utf8')];
      return new Promise(() => {});
    });
    app.waits();
    app.server.next();
    assert.ok(await app.until(killed, LONG));
    app.backend.close();
    writeFileSync(ownPath, kept);
    const again = sim({ ownPath, renewed: true, server: app.server, first: { mode: host.mode, selectedProfile: host.selectedProfile, recovery: host.recovery, run: { phase: 'idle', startedAt: null } } });
    t.after(() => again.backend.close());
    assert.ok(await visits(again, 'p2'), JSON.stringify(again.what()));
  });

  test('a pause while the last work is put aside: Continue begins the next visit', async (t) => {
    const app = await collecting(t);
    let paused;
    after(app, 'save-current', () => void (paused = app.backend.command({ type: 'pause' })));
    app.waits();
    app.server.next();
    assert.ok(await app.until(() => paused, LONG));
    await paused;
    await sleep(2500);
    assert.equal(begun(app.log).length, 1, 'it began although it is paused');
    assert.ok((await app.backend.command({ type: 'resume' })).ok);
    assert.ok(await visits(app, 'p2'), JSON.stringify(app.what()));
    assert.ok(!begun(app.log).includes('resume'), 'the last one was collected whole');
  });

  test('a visit that is paused goes on as a visit', async (t) => {
    const app = await collecting(t);
    await app.backend.command({ type: 'pause' });
    await app.backend.command({ type: 'resume' });
    assert.ok(await visits(app, 'p1'), JSON.stringify(app.what()));
    assert.deepEqual(app.controller.state.recovery.saved, []);
  });

  test('work of all that its owner stopped before the update stays stopped', async (t) => {
    for (const recovery of [{ current: null, saved: [OLD], canSave: false }, { current: OLD, saved: [], canSave: true }]) {
      const app = sim({ first: { mode: 'all', recovery } });
      t.after(() => app.backend.close());
      await sleep(2500);
      assert.deepEqual([app.log, app.server.asked], [[], []]);
    }
  });

  test('Continue after Stop is about all profiles, as the server draws them', async (t) => {
    const app = await collecting(t, { first: { mode: 'all', recovery: { current: OLD, saved: [], canSave: true } } });
    await app.backend.command({ type: 'stop' });
    await sleep(1500);
    const before = begun(app.log).length;
    await app.backend.command({ type: 'resume' });
    assert.ok(await visits(app, 'p1'), JSON.stringify(app.what()));
    assert.equal(begun(app.log).length, before + 1);
    assert.ok(JSON.parse(app.what().own).rota.on);
  });

  test('a profile that the owner picks is shown, and left to them', async (t) => {
    const app = await collecting(t);
    app.ends();
    assert.ok(await visits(app, 'p2'));
    await app.backend.command({ type: 'pause' });
    assert.ok((await app.backend.command({ type: 'select-profile', name: 'p4' })).ok);
    await sleep(1200);
    assert.equal(app.view().engine.selected, 'p4');
    const before = app.log.length;
    await app.backend.command({ type: 'collect' });
    await sleep(500);
    assert.deepEqual(begun(app.log.slice(before)), ['start'], 'what the owner wants is collected whole');
  });
});
