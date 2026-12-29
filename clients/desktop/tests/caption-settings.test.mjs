// The caption computers between two apps and the server. The host is invented: it takes every
// request and keeps the list as the real one does, which `tests/host/captions.test.mjs` checks.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { APP_SETTINGS } from '../../../server/generated/app-settings.ts';
import { AppSettings } from '../out/test/app-settings.mjs';
import { EngineBackend } from '../out/test/engine-backend.mjs';
import { Own } from '../out/test/own.mjs';

const DESK = 'http://10.0.0.2:11434';
const ATTIC = 'http://10.0.0.3:11434';
const HERE = 'http://127.0.0.1:11434';
const NAME = 'caption_computers';
const list = (computers, more = {}) => ({ computers: computers.map(([address, model = 'demo', name = '']) => ({ name, address, model })), mode: 'auto', order: [], limit: null, ...more });
const slots = (...computers) => [0, 1, 2, 3].map((at) => (computers[at] ? { provider: 'ollama', origin: computers[at], model: 'demo' } : null));

/** What the server holds, by the rules that `tests/app-settings.test.mjs` tries. */
class Server {
  value = APP_SETTINGS[NAME].default;
  from = 'default';
  sent = 0;
  ask = async ({ body }) => {
    const wish = body?.settings[NAME];
    if (wish && !(body.first && this.from === 'computer')) {
      // The database gives the parts back in another order.
      this.value = Object.fromEntries(Object.entries(structuredClone(wish.value)).reverse());
      this.from = 'computer';
      this.sent++;
    }
    return { status: 200, body: { computer: 'one', settings: { [NAME]: { value: this.value, from: this.from } }, refused: [] } };
  };
}

async function app(t, server, automaticCaptions, names = {}) {
  const settings = new AppSettings(undefined, server.ask);
  const own = new Own();
  for (const [address, name] of Object.entries(names)) own.name(address, name);
  const backend = new EngineBackend({ settings, own });
  t.after(() => backend.close());
  const requests = [];
  const state = {
    activity: [], mode: 'all', selectedProfile: '', profiles: [], connection: { phase: 'ready', bootstrapSelected: true, server: 'http://127.0.0.1:1' }, preferences: { extensiveTracing: false },
    browser: { address: '' }, run: { phase: 'idle', retryAt: undefined, progress: null, startedAt: null }, recovery: { current: null, saved: [] }, automaticCaptions,
  };
  let ok = true;
  backend.host = {
    setHandsOn() {},
    controller: {
      enrolled: '/connection.json', busy: false, state,
      async execute(request) {
        requests.push(request);
        await null;
        const held = state.automaticCaptions;
        if (!ok) return { ok, message: '' };
        if (request.type === 'caption-choice') state.automaticCaptions = { ...held, choice: request.choice };
        if (request.type === 'auto-captions') {
          const { action, slot, origin, model, threshold } = request;
          if (!held) state.automaticCaptions = { slots: slots(), threshold: null, choice: undefined };
          if (action === 'limit') state.automaticCaptions = { ...held, threshold };
          else state.automaticCaptions = { ...state.automaticCaptions, slots: state.automaticCaptions.slots.map((one, at) => (at !== slot - 1 ? one : action === 'save' ? { provider: 'ollama', origin, model } : null)) };
        }
        return { ok, message: '' };
      },
    },
  };
  backend.publish(state);
  const settled = async (seconds = 1) => {
    await settings.sync();
    t.mock.timers.tick(seconds * 1_000);
    for (let turn = 0; turn < 50; turn++) await null;
  };
  return { backend, state, own, requests, settled, settings, fails: (value) => (ok = !value) };
}
const clock = (t) => t.mock.timers.enable({ apis: ['setInterval', 'Date'], now: 1_800_000_000_000 });

test('the list from before goes to a server that has none, once', async (t) => {
  clock(t);
  const server = new Server();
  const { settled, requests } = await app(t, server, { slots: slots(HERE, DESK), threshold: 20, choice: { mode: 'chosen', order: [1, 3, 0] } }, { [DESK]: '서재\nPC' });
  await settled();
  await settled();
  await settled();
  assert.deepEqual({ ...server.value }, list([[HERE], [DESK, 'demo', '서재PC']], { mode: 'chosen', order: [DESK, HERE], limit: 20 }));
  assert.equal(server.sent, 1);
  assert.deepEqual(requests.filter(({ type }) => type !== 'preferences'), []);
});

test('order, limit and names are followed, and a new computer waits for the owner', async (t) => {
  clock(t);
  const server = new Server();
  server.from = 'all';
  server.value = list([[HERE], [DESK, 'demo', '서재 PC'], [ATTIC, 'other', '다락']], { mode: 'chosen', order: [ATTIC, DESK, HERE], limit: 30 });
  const { backend, state, own, settled } = await app(t, server, { slots: slots(HERE, DESK), threshold: null });
  await settled();
  assert.deepEqual([state.automaticCaptions.threshold, state.automaticCaptions.choice, own.state.names], [30, { mode: 'chosen', order: [1, 0] }, { [DESK]: '서재 PC' }]);
  assert.equal(state.automaticCaptions.slots[2], null, 'no photo goes there yet');
  const offer = { name: '다락', address: ATTIC, model: 'other', changed: false };
  assert.deepEqual(backend.view().engine.captionOffers, [offer]);
  // A change here keeps what is offered.
  await backend.command({ type: 'caption-limit', seconds: 40 });
  await settled();
  assert.deepEqual([server.value.limit, server.value.computers.length, server.value.order], [40, 3, [ATTIC, DESK, HERE]]);
  assert.deepEqual(backend.view().engine.captionOffers, [offer]);
  assert.equal((await backend.command({ type: 'caption-accept', address: ATTIC, model: 'unseen' })).ok, false, 'another model than the one shown');
  assert.equal((await backend.command({ type: 'caption-accept', address: ATTIC, model: 'other' })).ok, true);
  await settled();
  await settled();
  assert.deepEqual([state.automaticCaptions.choice.order, server.value.order], [[2, 1, 0], [ATTIC, DESK, HERE]], 'it takes its place');
  assert.deepEqual([state.automaticCaptions.slots[2].origin, state.automaticCaptions.slots[2].model, own.state.names[ATTIC]], [ATTIC, 'other', '다락']);
  assert.equal(backend.view().engine.captionOffers, undefined);
  assert.equal(server.value.computers.find(({ address }) => address === ATTIC).name, '다락');
});

test('a computer that was taken off here, or declined, is not offered again', async (t) => {
  clock(t);
  const server = new Server();
  server.from = 'computer';
  server.value = list([[HERE], [DESK], [ATTIC]]);
  const { backend, settled } = await app(t, server, { slots: slots(HERE, DESK), threshold: null });
  await settled();
  assert.equal((await backend.command({ type: 'caption-remove', slot: 1 })).ok, true);
  await settled();
  assert.deepEqual(backend.view().engine.captionOffers.map(({ address }) => address), [ATTIC]);
  assert.equal((await backend.command({ type: 'caption-decline', address: DESK })).ok, false);
  assert.equal((await backend.command({ type: 'caption-decline', address: ATTIC })).ok, true);
  await settled();
  assert.equal(backend.view().engine.captionOffers, undefined);
  assert.deepEqual(server.value.computers.map(({ address }) => address), [HERE]);
});

test('another model is offered in the place of the same computer, and a fourth one has none', async (t) => {
  clock(t);
  const server = new Server();
  server.from = 'computer';
  const fourth = 'http://10.0.0.4:11434';
  server.value = list([[HERE, 'better'], [DESK], [ATTIC], [fourth]]);
  const { backend, state, settled } = await app(t, server, { slots: slots(HERE, DESK, ATTIC), threshold: null });
  await settled();
  assert.deepEqual(backend.view().engine.captionOffers.map(({ address, changed }) => [address, changed]), [[HERE, true], [fourth, false]]);
  const refused = await backend.command({ type: 'caption-accept', address: fourth, model: 'demo' });
  assert.match(refused.message, /세 대까지/);
  assert.equal((await backend.command({ type: 'caption-accept', address: HERE, model: 'better' })).ok, true);
  assert.equal(state.automaticCaptions.slots[0].model, 'better');
});

test('what cannot be followed now is tried again later, and nobody is told', async (t) => {
  clock(t);
  const server = new Server();
  server.from = 'all';
  server.value = list([[HERE]], { limit: 30 });
  const { backend, state, requests, settled, fails } = await app(t, server, { slots: slots(HERE), threshold: null });
  const limits = () => requests.filter(({ action }) => action === 'limit').length;
  fails(true);
  await settled();
  await settled();
  await settled();
  assert.deepEqual([limits(), backend.view().said], [1, undefined]);
  fails(false);
  await settled(300);
  await settled();
  assert.deepEqual([limits(), state.automaticCaptions.threshold], [2, 30]);
});

test('a refused change here is not sent to the server', async (t) => {
  clock(t);
  const server = new Server();
  server.from = 'computer';
  server.value = list([[HERE]]);
  const { backend, settled, fails } = await app(t, server, { slots: slots(HERE), threshold: null });
  await settled();
  fails(true);
  assert.equal((await backend.command({ type: 'caption-save', slot: 1, address: DESK, model: 'demo' })).ok, false);
  await settled();
  assert.equal(server.sent, 0);
});

test('the first computer of an app takes over what the setting says', async (t) => {
  clock(t);
  const server = new Server();
  server.from = 'all';
  server.value = list([[DESK, 'demo', '서재 PC']], { mode: 'chosen', order: [DESK], limit: 30 });
  const { backend, state, settled } = await app(t, server, undefined);
  state.captionHome = { archive: 'here', ollama: false, models: [] };
  await settled();
  assert.equal((await backend.command({ type: 'caption-accept', address: DESK, model: 'demo' })).ok, true);
  await settled();
  await settled();
  const { threshold, choice, slots: [first] } = state.automaticCaptions;
  assert.deepEqual([first.origin, threshold, choice], [DESK, 30, { mode: 'chosen', order: [0] }]);
  assert.deepEqual([server.value.limit, server.value.mode, server.value.order], [30, 'chosen', [DESK]]);
});

test('a change here keeps the offer of a model, and what came to the server meanwhile', async (t) => {
  clock(t);
  const server = new Server();
  server.from = 'computer';
  server.value = list([[HERE, 'better']]);
  const { backend, state, settled } = await app(t, server, { slots: slots(HERE), threshold: null });
  await settled();
  server.value = list([[HERE, 'better'], [DESK]], { limit: 30 });
  await backend.command({ type: 'caption-choice', mode: 'own', order: [] });
  await backend.command({ type: 'caption-name', address: HERE, name: '거실' });
  await settled();
  await settled();
  assert.deepEqual([server.value.limit, server.value.mode, state.automaticCaptions.threshold], [30, 'own', 30]);
  assert.deepEqual(backend.view().engine.captionOffers.map(({ address, model }) => [address, model]), [[HERE, 'better'], [DESK, 'demo']]);
  assert.equal(server.value.computers.find(({ address }) => address === HERE).name, '', 'each app means another computer by it');
  // Without it the app keeps its model.
  await backend.command({ type: 'caption-decline', address: HERE });
  await settled();
  assert.deepEqual([server.value.computers.find(({ address }) => address === HERE).model, state.automaticCaptions.slots[0].model], ['demo', 'demo']);
});

test('two computers that are accepted at once both find a place', async (t) => {
  clock(t);
  const server = new Server();
  server.from = 'computer';
  server.value = list([[HERE], [DESK], [ATTIC]]);
  const { backend, state, settled } = await app(t, server, { slots: slots(HERE), threshold: null });
  await settled();
  const answers = await Promise.all([DESK, ATTIC].map((address) => backend.command({ type: 'caption-accept', address, model: 'demo' })));
  assert.deepEqual(answers.map(({ ok }) => ok), [true, true]);
  assert.deepEqual(state.automaticCaptions.slots.map((one) => one?.origin), [HERE, DESK, ATTIC, undefined]);
});

test('one address with two models counts once, and its second place is not free', async (t) => {
  clock(t);
  const server = new Server();
  const both = slots(HERE, HERE);
  both[1].model = 'second';
  const { backend, settled, state } = await app(t, server, { slots: both, threshold: null });
  await settled();
  await settled();
  assert.deepEqual([server.value.computers.length, backend.view().engine.captionOffers], [1, undefined]);
  server.value = list([[HERE], [DESK]]);
  await settled();
  await backend.command({ type: 'caption-accept', address: DESK, model: 'demo' });
  assert.deepEqual(state.automaticCaptions.slots.map((one) => one?.origin), [HERE, HERE, DESK, undefined]);
});
