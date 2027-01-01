// An app of which only the host and the server are played: the host keeps what is present, put aside and chosen as the real one does, and the server draws.
import { AppSettings } from '../../out/test/app-settings.mjs';
import { EngineBackend } from '../../out/test/engine-backend.mjs';
import { Own } from '../../out/test/own.mjs';
import { state } from './host-state.mjs';

export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
export const NAMES = ['p1', 'p2', 'p3', 'p4', 'p5'];

export function sim({ ownPath, first = {}, settings = new AppSettings(), renewed = false, server, slow = {} } = {}) {
  const own = new Own(ownPath);
  const log = [];
  server ??= { drawn: true, on: true, number: 1, at: 0, names: NAMES, up: true, asked: [] };
  const askLibrary = async ({ method, path, body }) => {
    if (!server.up) return { status: 0 };
    if (path === '/chosen' && method === 'GET' && server.answers) await server.answers();
    if (path === '/chosen' && method === 'GET') return { status: 200, body: { most: 5, sets: 3, now: new Date().toISOString(), mine: [], others: [], picked: [], drawn: server.drawn } };
    if (path === '/chosen/now') return { status: 200, body: { most: 5, sets: 3, now: new Date().toISOString(), mine: [], others: [], picked: [], drawn: server.drawn } };
    if (path === '/rota/next') {
      server.asked.push(body.after?.became ?? '');
      if (body.after?.turn === server.number) server.next();
      const { number, at, names } = server;
      return { status: 200, body: { on: server.on, now: new Date().toISOString(), ...(names.length ? { turn: { number, profile: at, username: names[at], since: '' } } : { again_at: new Date(Date.now() + 600_000).toISOString() }), five: names.map((username, id) => ({ id, username, had: id < at })) } };
    }
    return { status: 404 };
  };
  server.next ??= () => {
    server.number++;
    server.at = (server.at + 1) % server.names.length;
  };
  const backend = new EngineBackend({ own, settings, askLibrary, renewed, askVersion: async () => ({ status: 200, body: { version: '0.01.10', can: ['ask_rota'] } }) });
  let runs = 0;
  let campaigns = 0;
  const controller = {
    busy: false,
    enrolled: 'x',
    async online() { return true; },
    state: state({ profiles: NAMES.map((username) => ({ username, folder: username })), mode: 'all', selectedProfile: null, ...first }),
    set(more) {
      this.state = { ...this.state, ...more, run: { ...this.state.run, ...more.run } };
      backend.publish(this.state);
    },
    async execute(request) {
      const s = this.state;
      const { type } = request;
      log.push(type + (request.visit ? ':visit' : '') + (request.username ? `:${request.username}` : '') + (request.campaignId ? `:${request.campaignId}` : ''));
      if (slow[type]) {
        this.busy = true;
        await slow[type]();
        this.busy = false;
      }
      const run = (more) => ({ phase: 'idle', startedAt: null, progress: null, message: '', ...more });
      let next;
      if (type === 'start') {
        if (s.recovery.current) return { ok: false, code: 'configuration', message: '' };
        const name = s.mode === 'one' ? s.selectedProfile : null;
        const id = `c${++campaigns}`;
        next = { visit: request.visit && name ? true : undefined, run: run({ phase: 'working', startedAt: `run ${++runs}`, progress: name ? { profile: name, posts_processed: 0 } : null }), recovery: { ...s.recovery, current: { profile_username: name, campaign_id: id, job_id: `j${id}`, disposition: 'resumable' }, canSave: false } };
      } else if (type === 'resume') {
        if (!s.recovery.current) return { ok: false, code: 'configuration', message: '' };
        const name = s.recovery.current.profile_username;
        next = { visit: (request.visit && name) || s.visit ? true : undefined, run: run({ phase: 'working', startedAt: `run ${++runs}`, progress: name ? { profile: name, posts_processed: 0 } : null }), recovery: { ...s.recovery, canSave: false } };
      } else if (type === 'stop') {
        next = { run: { ...s.run, phase: 'needs_attention', situation: 'paused', retryAt: undefined, waitReason: undefined }, recovery: { ...s.recovery, canSave: !!s.recovery.current } };
      } else if (type === 'save-current') {
        if (!s.recovery.current || !s.recovery.canSave) return { ok: false, code: 'configuration', message: '' };
        next = { visit: undefined, recovery: { current: null, saved: [...s.recovery.saved, s.recovery.current], canSave: false } };
      } else if (type === 'restore') {
        const r = s.recovery.saved.find((one) => one.campaign_id === request.campaignId);
        if (!r || s.recovery.current) return { ok: false, code: 'configuration', message: '' };
        next = { visit: undefined, mode: r.profile_username === null ? 'all' : 'one', selectedProfile: r.profile_username ?? s.selectedProfile, run: run({}), recovery: { current: r, saved: s.recovery.saved.filter((one) => one !== r), canSave: true } };
      } else if (type === 'select-profile') {
        if (s.recovery.current) return { ok: false, code: 'configuration', message: '' };
        next = { visit: undefined, mode: 'one', selectedProfile: request.username, run: run({}) };
      } else if (type === 'set-mode') {
        if (s.recovery.current) return { ok: false, code: 'configuration', message: '' };
        next = { visit: undefined, mode: request.mode, run: run({}) };
      } else next = {};
      this.state = { ...s, ...next };
      backend.publish(this.state);
      return { ok: true, message: '' };
    },
  };
  backend.host = { setHandsOn() {}, controller };
  backend.publish(controller.state);
  const what = () => {
    const s = controller.state;
    return { mode: s.mode, selected: s.selectedProfile, phase: s.run.phase, retryAt: s.run.retryAt, current: s.recovery.current && `${s.recovery.current.profile_username}/${s.recovery.current.campaign_id}`, saved: s.recovery.saved.map((r) => `${r.profile_username}/${r.campaign_id}`), visit: s.visit, own: JSON.stringify(own.state) };
  };
  return {
    backend, controller, own, log, server, what,
    /** The run at hand ends well: its job is over, and the server knows. */
    ends(known = true) {
      controller.set({ visit: undefined, run: { phase: 'completed' }, recovery: { ...controller.state.recovery, current: null, canSave: false } });
      if (known) server.next();
    },
    /** The run at hand waits. */
    waits(waitReason = 'pace_rest', more = {}) {
      controller.set({ run: { phase: 'idle', retryAt: new Date(Date.now() + 3_600_000).toISOString(), waitReason, ...more } });
    },
    async until(test, most = 8000) {
      for (let waited = 0; waited < most && !test(); waited += 50) await sleep(50);
      return test();
    },
    view: () => backend.view(),
  };
}
