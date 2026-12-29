/** Whatever the owner asks for, in whatever order and however fast, every request is answered and the app does the last one. */
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { test } from 'node:test';
import { AppSettings } from '../../out/test/app-settings.mjs';
import { EngineBackend } from '../../out/test/engine-backend.mjs';
import { Own } from '../../out/test/own.mjs';
import { app, chance, hour, minute, paused } from './pace-world.mjs';

const NAMES = ['sample.one', 'sample.two', 'sample.three'];

/** What the server keeps, and an engine that works on it for as long as the test says. */
class Server {
  current = null;
  saved = [];
  left = Object.fromEntries(NAMES.map((name) => [name, 6]));
  offline = false;
  running = 0;
  /** Work that somebody ended on the server. The app hears of it with its next look only. */
  over = new Set();
  /** Whose work was begun last. */
  begun = [];
  /** What no app may ask for. */
  wrong = [];
  constructor(below) {
    this.below = below;
  }
  catalog() {
    const { offline, current, saved } = this;
    return {
      profiles: offline ? [] : NAMES.map((username, index) => ({ id: index + 1, username })),
      recovery: current && { ...current },
      saved_runs: offline ? [] : saved.map((run) => ({ ...run })),
      can_save_current: !offline && current !== null,
      cooldown_readiness: !current ? 'blocked' : offline ? 'temporarily_unverified' : 'ready',
    };
  }
  answer(ok, more = {}) {
    const { result, ...outcome } = more;
    return {
      result: { ok, message: ok ? 'Done.' : 'Not done.', summary: {}, ...result },
      catalog: null,
      exitCode: ok ? 0 : 1,
      transportValid: true,
      stopped: false,
      ...outcome,
    };
  }
  stop() {
    this.stops = true;
    this.wake?.();
  }
  async run(mode, input, host) {
    this.running++;
    assert.equal(this.running, 1, 'two engines at once');
    this.stops = false;
    try {
      return await this.does(mode, input, host);
    } finally {
      this.running--;
    }
  }
  async does(mode, input, host) {
    // A server that takes its time to answer, now and then.
    if (this.below(4) === 0) await new Promise((done) => setTimeout(done, 1_000 + this.below(4_000)));
    const away = () => this.answer(false, { result: { situation: 'server_lost' } });
    if (mode === 'check') return this.offline ? away() : this.answer(true);
    if (mode === 'profiles') {
      if (!this.offline) {
        if (this.over.has(this.current?.campaign_id)) this.current = null;
        this.saved = this.saved.filter((run) => !this.over.has(run.campaign_id));
      }
      const catalog = this.catalog();
      host.options.catalog(catalog);
      return this.answer(!this.offline, { catalog });
    }
    if (this.offline) return away();
    if (mode === 'save-run') {
      if (this.current?.campaign_id !== input.expectedCampaignId) this.wrong.push('save of another run');
      else {
        this.saved.push(this.current);
        this.current = null;
      }
      return this.answer(true);
    }
    if (mode === 'restore-run') {
      const at = this.saved.findIndex((run) => run.campaign_id === input.expectedCampaignId);
      if (this.current || at < 0) return this.refuses('restore that does not fit');
      [this.current] = this.saved.splice(at, 1);
      return this.answer(true);
    }
    if (mode !== 'run') throw new Error(mode);
    if (input.campaignId) {
      if (this.current?.campaign_id !== input.campaignId) return this.refuses('resume of another run');
      // The engine begins such work anew by itself.
      if (this.over.has(input.campaignId)) this.current = { ...this.current, campaign_id: randomUUID(), job_id: randomUUID() };
    } else {
      if (this.current) return this.refuses('start over a present run');
      const profile = input.profile ?? null;
      if (this.saved.some((run) => run.profile_username === profile)) this.wrong.push(`anew although kept: ${profile}`);
      this.current = { profile_username: profile, campaign_id: randomUUID(), job_id: randomUUID(), disposition: 'resumable' };
    }
    this.begun.push(this.current.profile_username);
    return this.collects(this.current.profile_username ? [this.current.profile_username] : NAMES);
  }
  /** The owner ends all unfinished work on the server's own screen. */
  ends() {
    for (const run of [this.current, ...this.saved]) if (run) this.over.add(run.campaign_id);
  }
  refuses(why) {
    this.wrong.push(why);
    return this.answer(false);
  }
  async collects(names) {
    const seconds = (time) => new Promise((done) => setTimeout(done, time * 1_000));
    for (const name of names) {
      while (this.left[name] > 0) {
        if (!this.stops) await Promise.race([seconds(20), new Promise((done) => (this.wake = done))]);
        // The photo at hand is finished first.
        if (this.stops) {
          await seconds(this.below(2) ? 0.1 : 1 + this.below(5));
          return this.answer(false, { stopped: true });
        }
        if (this.offline) return this.answer(false, { result: { situation: 'server_lost' } });
        const happens = this.below(20);
        if (happens === 0) return this.answer(false, { result: { summary: paused('pace_limit', 60 + this.below(600)) } });
        if (happens === 1) return this.answer(false, { result: { situation: 'page_ended' } });
        this.left[name]--;
      }
    }
    this.current = null;
    return this.answer(true);
  }
}
const ASKS = [
  ...['pause', 'resume', 'collect', 'stop', 'cancel-wait', 'all-profiles', 'check-connection', 'dismiss', 'files-seen'].map((type) => () => ({ type })),
  ...['select-profile', 'switch-profile'].map((type) => (pick) => ({ type, name: pick(NAMES) })),
];

/** The app with an owner in front of it. */
async function begin(t, below) {
  const settings = new AppSettings();
  settings.change('auto_resume', true);
  let backend;
  const a = app(t, { current: null, publish: (state) => backend?.publish(state) });
  const server = new Server(below);
  a.state.run = (...args) => server.run(...args);
  a.state.stops = { push: () => server.stop() };
  backend = new EngineBackend({ own: new Own(), settings });
  backend.host = { setHandsOn() {}, controller: a.controller };
  await a.controller.initialize();
  await a.time.advance(10_000);
  const asked = [];
  return {
    server,
    controller: a.controller,
    time: a.time,
    asked,
    ask(command) {
      const request = { command };
      asked.push(request);
      void backend.command(command).then((answer) => (request.answer = answer));
      return request;
    },
    /** Nothing more is collected from now on. */
    async standsStill() {
      await a.time.advance(minute);
      const left = JSON.stringify(server.left);
      await a.time.advance(20 * minute);
      return JSON.stringify(server.left) === left;
    },
    async end() {
      await a.controller.close();
      backend.publish = () => {};
      backend.close();
      a.time.ends();
    },
  };
}

test('every request is answered and the last one is done, whatever the owner asks for and however fast', async (t) => {
  const seeds = Number(process.env['MUSELENS_TEST_SEEDS'] ?? 15);
  for (let seed = 1; seed <= seeds; seed++) {
    const below = chance(seed);
    const pick = (from) => from[below(from.length)];
    const { server, controller, time, asked, ask, standsStill, end } = await begin(t, below);
    const why = (what) =>
      `seed ${seed}: ${what}. ${controller.state.run.phase} after ${asked.map(({ command: { type, name }, answer }) => `${type}${name ? ` ${name}` : ''} (${answer ? (answer.code ?? answer.ok) : 'no answer'})`).join(', ')}`;
    for (let i = 0; i < 14; i++) {
      if (below(8) === 0) server.offline = !server.offline;
      if (below(5) === 0) server.ends();
      ask(pick(ASKS)(pick));
      const wait = pick([0, 0, 100, 2_000, 30_000, 3 * minute]);
      if (wait) await time.advance(wait);
      else if (below(2)) await time.idle();
    }
    server.offline = false;
    await time.advance(5 * minute);
    assert.ok(asked.every(({ answer }) => answer), why('a request without an answer'));

    // Whatever was before, now the owner wants one thing, and gets it.
    ask({ type: 'pause' });
    ask({ type: 'check-connection' });
    await time.advance(minute);
    const name = pick(NAMES);
    if (below(3) === 0) server.ends();
    const chosen = ask({ type: 'switch-profile', name });
    await time.advance(1.5 * minute);
    assert.ok(chosen.answer?.ok, why('the profile was not changed'));
    assert.equal(controller.state.selectedProfile, name, why('another profile'));
    if (server.left[name] > 0) assert.equal(server.begun.at(-1), name, why('another profile was begun'));
    ask({ type: 'pause' });
    assert.ok(await standsStill(), why('it went on after a pause'));

    // Begun and paused at once, at any moment of the beginning.
    if (below(3) === 0) ask({ type: 'check-connection' });
    ask(pick([{ type: 'resume' }, { type: 'collect' }, { type: 'switch-profile', name }]));
    const wait = pick([0, 0, 1, 40, 60, 1_000]);
    if (wait) await time.advance(wait);
    if (below(2)) await time.idle();
    ask({ type: 'pause' });
    assert.ok(await standsStill(), why('it went on after a pause at the beginning'));

    ask({ type: 'resume' });
    await time.advance(hour);
    assert.equal(server.left[name], 0, why('it was not finished'));
    assert.deepEqual(server.wrong, [], why('the server was asked for what does not fit'));
    await end();
  }
});

test('whoever is chosen is collected, also when the server ended the work that was put aside', async (t) => {
  // Chosen and begun one after the other, as by the command line, or at once, as by the screen.
  for (const ways of [['select-profile', 'collect'], ['select-profile', 'resume'], ['switch-profile']])
    for (const everybody of [false, true]) {
      const { server, controller, time, ask, end } = await begin(t, () => 2);
      const does = async (command) => {
        const request = ask(command);
        await time.advance(minute);
        assert.ok(request.answer?.ok, `${command.type}: ${JSON.stringify(request.answer)}`);
      };
      await does(everybody ? { type: 'all-profiles' } : { type: 'select-profile', name: NAMES[0] });
      await does({ type: 'collect' });
      await does({ type: 'stop' });
      await does({ type: 'switch-profile', name: NAMES[1] });
      await does({ type: 'stop' });
      server.ends();
      if (everybody) await does({ type: 'all-profiles' });
      for (const type of everybody ? ['collect'] : ways) await does({ type, name: NAMES[0] });
      const chosen = everybody ? null : NAMES[0];
      assert.equal(server.begun.at(-1), chosen, `${ways}`);
      assert.equal(server.begun.length, 3, 'one run for each request');
      if (!everybody) assert.equal(controller.state.selectedProfile, chosen);
      assert.deepEqual(server.wrong, []);
      await end();
    }
});
