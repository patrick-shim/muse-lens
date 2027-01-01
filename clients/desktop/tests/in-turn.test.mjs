import { test } from 'node:test';
import assert from 'node:assert/strict';
import { InTurn } from '../out/test/in-turn.mjs';

const saved = (name, disposition = 'resumable') => ({ profile_username: name, campaign_id: `c-${name}`, job_id: `j-${name}`, disposition });

/** A host that only remembers what is chosen and collected. */
function world({ stopped, more = [] }) {
  const own = { state: {}, change: (now) => Object.assign(own.state, now) };
  const did = [];
  /** All that each run was asked with. */
  const given = [];
  const state = {
    mode: 'all',
    selectedProfile: null,
    profiles: ['one', 'two', 'three', 'four'].map((username) => ({ username })),
    recovery: { current: null, saved: [...stopped.map((name) => saved(name)), ...more], canSave: false },
    run: { phase: 'idle', startedAt: null, progress: null },
  };
  let runs = 0;
  const refuses = new Set();
  const lost = new Set();
  const inTurn = new InTurn({
    own,
    state: () => state,
    knows: async () => undefined,
    choose: async (command) => {
      const name = command.name ?? null;
      did.push(`choose ${name ?? 'all'}`);
      if (lost.has(name)) return { ok: true };
      Object.assign(state, { mode: name ? 'one' : 'all', selectedProfile: name });
      const { saved: kept, current } = state.recovery;
      const back = kept.find(({ profile_username }) => profile_username === name) ?? null;
      state.recovery = { ...state.recovery, current: back, saved: [...kept.filter((work) => work !== back), ...(current ? [current] : [])] };
      return { ok: true };
    },
    run: async (...asked) => {
      given.push(asked);
      if (refuses.has(state.selectedProfile)) return { ok: false, code: 'refused', message: '' };
      did.push(`collect ${state.selectedProfile ?? 'all'}`);
      state.run = { phase: 'working', startedAt: `run ${++runs}`, progress: { saved: 0 } };
      return { ok: true };
    },
    letsGo: async () => {
      did.push('let go');
      state.recovery = { ...state.recovery, current: null };
      state.run = { ...state.run, phase: 'needs_attention', situation: 'paused', claimWait: undefined };
    },
    changed() {},
    saved: () => state.run.progress?.saved ?? 0,
  });
  return {
    inTurn, state, own, did, given, refuses, lost,
    async end(run) {
      state.run = { ...state.run, ...run };
      if (run.phase === 'completed') state.recovery = { ...state.recovery, current: null };
      inTurn.follow(state);
      inTurn.follow(state);
      await new Promise((done) => setTimeout(done, 5));
    },
  };
}

test('all profiles: the stopped ones go on first, one after the other, and count as one collection', async () => {
  const { inTurn, state, did, end } = world({ stopped: ['two', 'three'] });
  assert.equal((await inTurn.begin()).ok, true);
  assert.deepEqual(did.splice(0), ['choose two', 'collect two']);
  assert.equal(inTurn.left, 1);
  // Private is a matter of that profile only. Its work stays, and is not tried twice.
  await end({ phase: 'needs_attention', situation: 'profile_private', progress: { saved: 1 } });
  assert.deepEqual(did.splice(0), ['choose three', 'collect three']);
  assert.equal(inTurn.left, 0);
  await end({ phase: 'completed', progress: { saved: 3 } });
  assert.deepEqual(did.splice(0), ['choose all', 'collect all']);
  assert.deepEqual([inTurn.on, inTurn.between, inTurn.saved], [false, false, 4]);
  assert.deepEqual(inTurn.missed, [{ name: 'two', situation: 'profile_private' }]);
  // Paused and gone on with, it is still the same collection. The next one counts anew.
  state.recovery = { ...state.recovery, current: saved(null) };
  inTurn.decided({ type: 'resume' });
  assert.equal(inTurn.saved, 4);
  await end({ phase: 'completed', progress: { saved: 5 } });
  assert.deepEqual(did, []);
  inTurn.decided({ type: 'collect' });
  assert.equal(inTurn.saved, 0);
  assert.deepEqual(state.recovery.saved.map((work) => work.profile_username), ['two']);
});

test('an answer that the app cannot read is left with its profile, and the next one has its turn', async () => {
  const { inTurn, did, end } = world({ stopped: ['two', 'three'] });
  await inTurn.begin();
  did.length = 0;
  await end({ phase: 'needs_attention', situation: 'server_unread' });
  assert.deepEqual(did.splice(0), ['choose three', 'collect three']);
  await end({ phase: 'completed' });
  assert.deepEqual(did, ['choose all', 'collect all']);
  assert.deepEqual(inTurn.missed, [{ name: 'two', situation: 'server_unread' }]);
});

test('a row of posts that the server refuses is left with its profile, too', async () => {
  const { inTurn, did, end } = world({ stopped: ['two', 'three'] });
  await inTurn.begin();
  did.length = 0;
  await end({ phase: 'needs_attention', situation: 'server_disagrees' });
  assert.deepEqual(did, ['choose three', 'collect three']);
  assert.deepEqual(inTurn.missed, [{ name: 'two', situation: 'server_disagrees' }]);
});

test('for all profiles an open question is no answer: it is asked again once, told, and the others go on', async () => {
  const { inTurn, did, given, end } = world({ stopped: ['two', 'three'] });
  await inTurn.begin({ asked: true });
  await end({ phase: 'needs_attention', situation: 'profile_replaced' });
  await end({ phase: 'completed' });
  assert.deepEqual(did, ['choose two', 'collect two', 'choose three', 'collect three', 'choose all', 'collect all']);
  assert.deepEqual(given, [[{ type: 'collect' }, { asked: true }], [{ type: 'collect' }, undefined], [{ type: 'collect' }, undefined]]);
  assert.deepEqual(inTurn.missed, [{ name: 'two', situation: 'profile_replaced' }]);
});

test('what concerns the account or the server stops them all, and a pause does not end the turns', async () => {
  const { inTurn, did, end } = world({ stopped: ['two', 'three'] });
  await inTurn.begin();
  did.length = 0;
  for (const situation of ['login_needed', 'challenge']) await end({ phase: 'needs_attention', situation });
  await end({ phase: 'paused' });
  assert.deepEqual(did, []);
  assert.equal(inTurn.on, true);
  await end({ phase: 'completed' });
  assert.deepEqual(did, ['choose three', 'collect three']);
});

test('the owner wants something else', async () => {
  for (const type of ['stop', 'select-profile', 'switch-profile', 'all-profiles']) {
    const { inTurn, did, end } = world({ stopped: ['two', 'three'] });
    await inTurn.begin();
    inTurn.decided({ type });
    await end({ phase: 'completed' });
    assert.deepEqual([inTurn.on, did], [false, ['choose two', 'collect two']], type);
  }
});

test('after a pause nothing begins, whenever it comes, and collecting takes up all that are left', async () => {
  const paused = async (when) => {
    const all = world({ stopped: ['two', 'three'] });
    await all.inTurn.begin();
    all.did.length = 0;
    await when(all);
    await new Promise((done) => setTimeout(done, 5));
    assert.deepEqual(all.did, ['choose all'], String(when));
    assert.deepEqual([all.inTurn.on, all.inTurn.between], [false, false]);
    assert.ok(all.inTurn.begin(), 'the others are still to come');
    await new Promise((done) => setTimeout(done, 5));
    assert.equal(all.did.at(-1), 'collect three');
  };
  const pause = ({ inTurn }) => inTurn.decided({ type: 'pause' });
  // The run was at its end when the word to stop reached it.
  await paused(async (all) => {
    assert.equal(pause(all), undefined, 'there is a run to stop');
    all.state.run = { ...all.state.run, phase: 'stopping' };
    await all.end({ phase: 'completed' });
  });
  // It ended, and nobody was told yet.
  await paused(async (all) => {
    all.state.run = { ...all.state.run, phase: 'completed' };
    all.state.recovery = { ...all.state.recovery, current: null };
    assert.equal(pause(all)?.ok, true);
    all.inTurn.follow(all.state);
  });
  // The next one is about to be chosen.
  await paused(async (all) => {
    all.state.run = { ...all.state.run, phase: 'completed' };
    all.state.recovery = { ...all.state.recovery, current: null };
    all.inTurn.follow(all.state);
    assert.equal(all.inTurn.between, true);
    assert.equal(pause(all)?.ok, true);
    assert.equal(all.inTurn.between, false);
  });
});

test('a pause that stopped a run keeps the turns, and they go on with it', async () => {
  const { inTurn, state, did, end } = world({ stopped: ['two', 'three'] });
  await inTurn.begin();
  inTurn.decided({ type: 'pause' });
  await end({ phase: 'paused' });
  assert.equal(inTurn.begin(), undefined, 'the present work goes on');
  inTurn.decided({ type: 'resume' });
  state.run = { phase: 'working', startedAt: 'again', progress: null };
  await end({ phase: 'completed' });
  assert.deepEqual(did.slice(2), ['choose three', 'collect three']);
});

test('asking twice begins once, and work that cannot go on is told and does not hold up the others', async () => {
  const { inTurn, did, end } = world({ stopped: ['three'], more: [saved('two', 'needs_attention')] });
  const first = inTurn.begin();
  assert.equal((await inTurn.begin()).ok, true);
  assert.equal((await first).ok, true);
  assert.deepEqual(did.splice(0), ['choose three', 'collect three']);
  await end({ phase: 'completed' });
  assert.deepEqual(did, ['choose all', 'collect all']);
  assert.deepEqual(inTurn.missed, [{ name: 'two', situation: 'problem' }]);
});

test('work that does not come back is told, and nobody else is collected from in its place', async () => {
  const { inTurn, did, lost, end } = world({ stopped: ['two', 'three', 'four'] });
  lost.add('two').add('four');
  await inTurn.begin();
  assert.deepEqual(did.splice(0), ['choose two', 'choose three', 'collect three']);
  await end({ phase: 'completed' });
  assert.deepEqual(did, ['choose four', 'choose all', 'collect all']);
  assert.deepEqual(inTurn.missed.map(({ name }) => name), ['two', 'four']);
});

test('the names of the missed outlive the app, and one that is collected from after all is none of them', async () => {
  const { inTurn, own, end } = world({ stopped: ['two', 'three'] });
  await inTurn.begin();
  await end({ phase: 'needs_attention', situation: 'list_unread' });
  await end({ phase: 'needs_attention', situation: 'profile_private' });
  assert.deepEqual(own.state.missed.map(({ name }) => name), ['two', 'three']);
  await end({ phase: 'working', progress: { saved: 0, profile: 'two' } });
  assert.deepEqual(own.state.missed, [{ name: 'three', situation: 'profile_private' }]);
  await end({ phase: 'working', progress: { saved: 0, profile: 'four' }, passed: [{ name: 'four', situation: 'profile_gone' }] });
  assert.deepEqual(own.state.missed.map(({ name }) => name), ['three', 'four']);
});

test('after a restart of the app the turns go on, and a refusal ends them', async () => {
  const { inTurn, own, state, did, refuses, end } = world({ stopped: ['three'] });
  own.state.everybody = true;
  Object.assign(state, { mode: 'one', selectedProfile: 'two', run: { phase: 'working', startedAt: 'before', progress: null } });
  state.recovery = { ...state.recovery, current: saved('two') };
  assert.equal(inTurn.begin(), undefined);
  refuses.add('three');
  await end({ phase: 'completed' });
  assert.deepEqual([did, inTurn.on, inTurn.between], [['choose three'], false, false]);
});

test('without stopped work, for one profile, and with stopped work over all it is one collection', async () => {
  assert.equal(world({ stopped: [] }).inTurn.begin(), undefined);
  assert.equal(world({ stopped: ['two'], more: [saved(null)] }).inTurn.begin(), undefined);
  // A profile that is no longer collected from.
  assert.equal(world({ stopped: ['gone'] }).inTurn.begin(), undefined);
  const { inTurn, state, own } = world({ stopped: ['two'] });
  own.state.everybody = true;
  Object.assign(state, { mode: 'one', selectedProfile: 'one' });
  assert.equal(inTurn.begin(), undefined);
  assert.equal(inTurn.on, false);
});

/** What the owner sees while the host is at this. */
const seen = ({ inTurn, state }, run) => {
  const view = { run, saved: 0, engine: { selected: state.selectedProfile ?? '' } };
  inTurn.tells(view);
  return view;
};

test('the chosen ones come in their order, nobody after them, and count as one collection', async () => {
  const all = world({ stopped: ['two'] });
  const { inTurn, did, end, own } = all;
  assert.equal((await inTurn.these(['three', 'two', 'one'])).ok, true);
  assert.deepEqual(did.splice(0), ['choose three', 'collect three']);
  assert.deepEqual(seen(all, { state: 'working' }).engine.chosen, { at: 1, all: 3, over: false, names: ['three', 'two', 'one'], left: ['three', 'two', 'one'], missed: [] });
  await end({ phase: 'completed', progress: { saved: 2 } });
  assert.deepEqual(did.splice(0), ['choose two', 'collect two']);
  await end({ phase: 'needs_attention', situation: 'profile_replaced', progress: { saved: 1, profile: 'two' } });
  assert.deepEqual(did.splice(0), ['choose one', 'collect one']);
  assert.deepEqual(seen(all, { state: 'working' }).engine.chosen, { at: 3, all: 3, over: false, names: ['three', 'two', 'one'], left: ['one'], missed: ['two'] });
  await end({ phase: 'completed', progress: { saved: 4 } });
  assert.deepEqual(did, []);
  assert.equal(inTurn.on, false);
  const { saved, engine } = seen(all, { state: 'done' });
  // Those of the last run are in the view already.
  assert.deepEqual([saved, engine.chosen.over, engine.missed], [3, true, [{ name: 'two', situation: 'profile_replaced' }]]);
  // Collecting once more is about one profile only.
  inTurn.decided({ type: 'collect' });
  assert.equal(inTurn.begin(), undefined);
  assert.equal(own.state.chosen, undefined);
});

test('the last of the chosen could not be had: it is told at the end like the others', async () => {
  const all = world({ stopped: [] });
  await all.inTurn.these(['one', 'two']);
  await all.end({ phase: 'completed', progress: { saved: 1 } });
  await all.end({ phase: 'needs_attention', situation: 'profile_private', progress: { saved: 0 } });
  const { run, engine } = seen(all, { state: 'needs_you', situation: 'profile_private' });
  assert.deepEqual([run, engine.missed], [{ state: 'done' }, [{ name: 'two', situation: 'profile_private' }]]);
});

test('the chosen that are left wait through a pause, a refusal and a restart of the app', async () => {
  const all = world({ stopped: [] });
  const { inTurn, did, end, refuses, state, own } = all;
  await inTurn.these(['one', 'two', 'three']);
  // Paused at the very end of a run.
  state.run = { ...state.run, phase: 'completed' };
  inTurn.decided({ type: 'pause' });
  await end({});
  assert.deepEqual([did.splice(0), inTurn.between], [['choose one', 'collect one'], false]);
  refuses.add('two');
  inTurn.decided({ type: 'collect' });
  assert.equal((await inTurn.begin()).ok, false);
  refuses.clear();
  did.length = 0;
  assert.equal((await inTurn.begin()).ok, true);
  assert.deepEqual(did.splice(0), ['choose two', 'collect two']);
  // The next app only knows what was kept.
  assert.deepEqual(own.state.chosen, { names: ['one', 'two', 'three'], left: ['two', 'three'] });
  const next = world({ stopped: [] });
  next.own.change(own.state);
  next.inTurn.decided({ type: 'collect' });
  await next.inTurn.begin();
  assert.deepEqual(next.did, ['choose two', 'collect two']);
});

test('a chosen one that is gone meanwhile is passed, and choosing something else ends the turns', async () => {
  const all = world({ stopped: [] });
  await all.inTurn.these(['one', 'nobody', 'two', 'three']);
  await all.end({ phase: 'completed' });
  assert.deepEqual(all.did, ['choose one', 'collect one', 'choose two', 'collect two']);
  assert.deepEqual(all.inTurn.missed, [{ name: 'nobody', situation: 'profile_off' }]);
  for (const type of ['stop', 'select-profile', 'all-profiles', 'collect-chosen']) {
    const one = world({ stopped: [] });
    await one.inTurn.these(['one', 'two']);
    one.inTurn.decided({ type });
    await one.end({ phase: 'completed' });
    assert.deepEqual([one.inTurn.on, one.did.length], [false, 2], type);
  }
});

test('a chosen one that another computer collects from is left to it, also when it is the last', async () => {
  const all = world({ stopped: [] });
  await all.inTurn.these(['one', 'two']);
  await all.end({ claimWait: 'browser_busy' });
  assert.deepEqual(all.did.splice(0), ['choose one', 'collect one', 'let go', 'choose two', 'collect two']);
  await all.end({ claimWait: 'claim_profile_unavailable' });
  assert.deepEqual(all.did, ['let go']);
  const { run, engine } = seen(all, { state: 'paused' });
  assert.deepEqual([run.state, engine.missed], ['done', [{ name: 'one', situation: 'other_computer' }, { name: 'two', situation: 'profile_off' }]]);
});

test('the work of one profile, and of all, waits for the other computer as before', async () => {
  const { inTurn, did, end } = world({ stopped: ['two'] });
  await inTurn.begin();
  await end({ claimWait: 'browser_busy' });
  assert.deepEqual(did, ['choose two', 'collect two']);
});

test('the owner changes what is to come: the present one goes on, or gives way to the next', async () => {
  const { inTurn, state, did, own, end } = world({ stopped: [] });
  await inTurn.these(['one', 'two', 'three']);
  did.splice(0);
  const change = (names, was = [...inTurn.comes]) => inTurn.change({ names, was });
  assert.equal((await change(['four', 'three', 'one'])).ok, true);
  assert.deepEqual([did, inTurn.comes], [[], ['one', 'four', 'three']], 'the present one is finished first');
  // It ended while the owner still looked at it, and does not come again.
  const seen = [...inTurn.comes];
  await end({ phase: 'completed', progress: { saved: 2 } });
  assert.deepEqual(did.splice(0), ['choose four', 'collect four']);
  await change(['one', 'three', 'four', 'two'], seen);
  assert.deepEqual([inTurn.comes, own.state.chosen.names], [['four', 'three', 'two'], ['one', 'four', 'three', 'two']]);
  // Taken out itself: what it saved stays and counts, and the next one has its turn.
  state.run.progress = { saved: 3 };
  await change(['three', 'two']);
  assert.deepEqual([did.splice(0), inTurn.saved, inTurn.comes], [['let go', 'choose three', 'collect three'], 5, ['three', 'two']]);
  await end({ phase: 'completed', progress: { saved: 1 } });
  assert.deepEqual(did.splice(0), ['choose two', 'collect two']);
  // Nothing is left, so it ends.
  await change([]);
  assert.deepEqual([did, inTurn.on, inTurn.over], [['let go'], false, false]);
  assert.equal((await change(['one'])).ok, false);
});

test('while the owner paused, taking out the present one begins nothing', async () => {
  const { inTurn, state, did, end } = world({ stopped: [] });
  await inTurn.these(['one', 'two', 'three']);
  inTurn.decided({ type: 'pause' });
  state.recovery.current = { profile_username: 'one' };
  await end({ phase: 'needs_attention', situation: 'paused' });
  did.splice(0);
  await inTurn.change({ names: ['three', 'two'], was: ['one', 'two', 'three'] });
  assert.deepEqual([did.splice(0), inTurn.comes, inTurn.between], [['let go'], ['three', 'two'], false]);
  inTurn.decided({ type: 'collect' });
  await inTurn.begin();
  assert.deepEqual(did, ['choose three', 'collect three']);
});

/** A visit that ended well and left so many posts of its profile. */
const visited = (left, more = {}) => ({ phase: 'completed', progress: { saved: 1, posts_processed: 50, posts_left: left, ...more } });

test('a run is a visit while others of the chosen wait, and collects everything otherwise', async () => {
  const several = world({ stopped: [] });
  await several.inTurn.these(['one', 'two'], { asked: true });
  await several.end({ phase: 'completed' });
  assert.deepEqual(several.given, [[{ type: 'collect' }, { asked: true, visit: true }], [{ type: 'collect' }, undefined]], 'the last one is none');
  const alone = world({ stopped: [] });
  await alone.inTurn.these(['one'], { asked: true });
  assert.deepEqual(alone.given, [[{ type: 'collect' }, { asked: true }]]);
  // All profiles, with stopped work first.
  const all = world({ stopped: ['two', 'three'] });
  await all.inTurn.begin();
  await all.end({ phase: 'completed' });
  assert.deepEqual(all.given.map(([, word]) => word), [undefined, undefined]);
});

test('a visit that left posts goes to the end of the chosen, and the next one has its turn', async () => {
  const all = world({ stopped: [] });
  const { inTurn, did, given, end, own } = all;
  await inTurn.these(['one', 'two', 'three']);
  did.splice(0);
  await end(visited(120, { profile: 'one' }));
  assert.deepEqual(did.splice(0), ['choose two', 'collect two']);
  assert.deepEqual(own.state.chosen, { names: ['one', 'two', 'three'], left: ['two', 'three', 'one'] });
  assert.deepEqual(seen(all, { state: 'working' }).engine.chosen, { at: 2, all: 3, over: false, names: ['one', 'two', 'three'], left: ['two', 'three', 'one'], missed: [], later: { name: 'one', posts: 50, left: 120 } });
  // Nothing was left of this one, so it is done.
  await end(visited(0));
  assert.deepEqual([did.splice(0), inTurn.comes], [['choose three', 'collect three'], ['three', 'one']]);
  await end(visited(7, { posts_processed: 50 }));
  assert.deepEqual([did.splice(0), inTurn.comes], [['choose one', 'collect one'], ['one', 'three']]);
  // Its turn has come again, so nothing is said of its last one.
  assert.deepEqual(seen(all, { state: 'working' }).engine.chosen.later, { name: 'three', posts: 50, left: 7 });
  await end(visited(70));
  assert.deepEqual([did.splice(0), inTurn.comes], [['choose three', 'collect three'], ['three', 'one']]);
  await end(visited(0));
  // The last one is alone, and collects all that is left of it.
  assert.deepEqual([did.splice(0), inTurn.comes, given.at(-1)], [['choose one', 'collect one'], ['one'], [{ type: 'collect' }, undefined]]);
  assert.equal(seen(all, { state: 'working' }).engine.chosen.later, undefined);
  await end({ phase: 'completed', progress: { saved: 1 } });
  assert.deepEqual([did, inTurn.on, inTurn.over, inTurn.saved], [[], false, true, 5]);
  assert.equal(given.filter(([, word]) => word?.visit).length, 5);
});

test('a profile of which as many posts are left as before does not come again in this turn', async () => {
  const all = world({ stopped: [] });
  const { inTurn, end, given } = all;
  await inTurn.these(['one', 'two', 'three']);
  // Each has a page that fails at every visit, and posts that count as done without being opened.
  for (const name of ['one', 'two', 'three']) await end(visited(1, { posts_processed: 12, profile: name }));
  assert.deepEqual(inTurn.comes, ['one', 'two', 'three']);
  await end(visited(1, { posts_processed: 12 }));
  await end(visited(1, { posts_processed: 12 }));
  // The last one is collected whole.
  assert.deepEqual([inTurn.comes, given.length, given.at(-1)], [['three'], 6, [{ type: 'collect' }, undefined]]);
  // A new turn knows nothing of that.
  await inTurn.these(['one', 'two']);
  await end(visited(1));
  assert.deepEqual(inTurn.comes, ['two', 'one']);
});

test('a visit that was sealed before the app closed comes once more, as its run cannot say what it left', async () => {
  const all = world({ stopped: [] });
  const { inTurn, did, end, own } = all;
  own.state.chosen = { names: ['one', 'two'], left: ['one', 'two'] };
  // Taken up by itself after the start, not begun in this turn.
  Object.assign(all.state, { mode: 'one', selectedProfile: 'one', run: { phase: 'working', startedAt: 'taken up', progress: { saved: 0, posts_processed: 0 } } });
  await end({ phase: 'completed' });
  assert.deepEqual([did.splice(0), inTurn.comes], [['choose two', 'collect two'], ['two', 'one']]);
  // So does one that was paused then and taken up again.
  all.state.run = { ...all.state.run, startedAt: 'after a pause' };
  await end({ phase: 'completed', progress: { saved: 0, posts_processed: 0 } });
  assert.deepEqual(inTurn.comes, ['one', 'two']);
  await end({ phase: 'completed', progress: { saved: 0, posts_processed: 0 } });
  // One that was begun here and found nothing is done.
  assert.deepEqual(inTurn.comes, ['two']);
});

test('a visit that failed or was stopped does not come again, whatever it left', async () => {
  const all = world({ stopped: [] });
  await all.inTurn.these(['one', 'two', 'three']);
  await all.end({ phase: 'needs_attention', situation: 'profile_private', progress: { saved: 0, posts_left: 9, profile: 'one' } });
  assert.deepEqual([all.inTurn.comes, all.inTurn.missed], [['two', 'three'], [{ name: 'one', situation: 'profile_private' }]]);
  // Another computer has it.
  await all.end({ claimWait: 'browser_busy', progress: { saved: 0, posts_left: 9 } });
  assert.deepEqual(all.inTurn.comes, ['three']);
});

test('the one at the end waits through a pause and a restart of the app, and the owner can take it out', async () => {
  const all = world({ stopped: [] });
  const { inTurn, did, end, own, state } = all;
  await inTurn.these(['one', 'two', 'three']);
  // Paused at the very end of the visit.
  state.run = { ...state.run, ...visited(30) };
  state.recovery = { ...state.recovery, current: null };
  assert.equal(inTurn.decided({ type: 'pause' })?.ok, true);
  await end({});
  assert.deepEqual([did.splice(0), inTurn.between, own.state.chosen.left], [['choose one', 'collect one'], false, ['two', 'three', 'one']]);
  // The next app only knows what was kept.
  const next = world({ stopped: [] });
  next.own.change(structuredClone(own.state));
  next.inTurn.decided({ type: 'collect' });
  await next.inTurn.begin();
  assert.deepEqual([next.did.splice(0), next.given], [['choose two', 'collect two'], [[{ type: 'collect' }, { visit: true }]]]);
  // The set of the schedule lost one of them meanwhile.
  next.inTurn.keeps(['one']);
  assert.deepEqual(next.inTurn.comes, ['two', 'one']);
  // The owner takes out the one that waits at the end: the present one goes on, and is the last.
  assert.equal((await next.inTurn.change({ names: ['two'], was: ['two', 'one'] })).ok, true);
  assert.deepEqual([next.did, next.inTurn.comes], [[], ['two']]);
  // It began as a visit, so what it left is collected right after it.
  await next.end(visited(12));
  assert.deepEqual([next.did.splice(0), next.inTurn.comes, next.given.at(-1)], [['choose two', 'collect two'], ['two'], [{ type: 'collect' }, undefined]]);
  // Whatever a whole collection says it left, nobody comes after it.
  await next.end(visited(12));
  assert.deepEqual([next.did, next.inTurn.on, next.inTurn.over], [[], false, true]);
});

test('a set of before this goes on as it was kept, and something else ends it with the one at the end', async () => {
  const kept = world({ stopped: ['two'] });
  kept.own.change({ chosen: { names: ['one', 'two', 'three'], left: ['two', 'three'] }, saved: 400 });
  kept.inTurn.decided({ type: 'collect' });
  await kept.inTurn.begin();
  assert.deepEqual([kept.did, kept.given, kept.inTurn.saved], [['choose two', 'collect two'], [[{ type: 'collect' }, { visit: true }]], 400]);
  for (const type of ['stop', 'select-profile', 'all-profiles', 'collect-chosen']) {
    const one = world({ stopped: [] });
    await one.inTurn.these(['one', 'two']);
    await one.end(visited(5));
    one.inTurn.decided({ type });
    await one.end(visited(5));
    assert.deepEqual([one.inTurn.on, one.own.state.chosen, one.did.length], [false, undefined, 4], type);
  }
});
