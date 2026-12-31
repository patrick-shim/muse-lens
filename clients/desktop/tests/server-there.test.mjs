// Whether the server is there: one answer for every screen, which another try does not take back.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { byHealth, viewFromState } from '../out/test/engine-view.mjs';
import { collecting } from '../out/test/collecting.mjs';
import { progress, state } from './fixtures/host-state.mjs';

test('there is one answer to whether the server is there', () => {
  const away = { trouble: 'server_away', parts: [], problems: [] };
  const seen = (first, health, well, lost) => {
    const view = { ...viewFromState(first), ...(health ? { health } : {}) };
    byHealth(view, well, lost);
    return [view.engine.connection, view.engine.trouble, view.serverReachable];
  };
  const lost = { phase: 'error', situation: 'server_lost', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' };
  const rests = { phase: 'paused', retryAt: new Date(Date.now() + 3_600_000).toISOString(), waitReason: 'pace_limit' };
  assert.deepEqual(seen(state()), ['connected', undefined, true]);
  // Nothing runs, so only the look at its health notices it.
  assert.deepEqual(seen(state(), away), ['problem', 'server_lost', false]);
  assert.deepEqual(seen(state({ run: rests }), away), ['problem', 'server_lost', false]);
  // The run finds out by itself.
  assert.deepEqual(seen(state({ run: { phase: 'working', progress } }), away), ['connected', undefined, true]);
  // During a rest the host asks again only now and then.
  assert.deepEqual(seen(state({ run: rests, connection: lost }), undefined, 2, 1), ['connected', undefined, true]);
  assert.deepEqual(seen(state({ run: rests, connection: lost }), undefined, 1, 2), ['problem', 'server_lost', false]);
  // Its own try then does not bring back what is over, and does not end what still lasts.
  const tries = { ...lost, phase: 'checking' };
  assert.deepEqual(seen(state({ run: rests, connection: tries }), undefined, 2, 1), ['checking', undefined, false]);
  assert.deepEqual(seen(state({ run: rests, connection: tries }), undefined, 1, 2), ['checking', 'server_lost', false]);
});

test('another try to reach the server does not take back that it is away', () => {
  const connection = { situation: 'server_lost', server: 'http://127.0.0.1:1', bootstrapSelected: true, message: '' };
  const seen = (more, options) => {
    const view = viewFromState(state({ connection: { ...connection, ...more } }), options);
    return [view.engine.connection, view.engine.trouble, collecting(view).notices.some(({ key }) => key === 'server')];
  };
  assert.deepEqual(seen({ phase: 'error' }), ['problem', 'server_lost', true]);
  assert.deepEqual(seen({ phase: 'checking' }), ['checking', 'server_lost', true]);
  // It answered, or nothing was wrong before.
  assert.deepEqual(seen({ phase: 'ready', situation: undefined }), ['connected', undefined, false]);
  assert.deepEqual(seen({ phase: 'checking', situation: undefined }), ['checking', undefined, false]);
  // The owner left the server that refuses it, so there is nothing to tell.
  assert.deepEqual(seen({ phase: 'checking', situation: 'connection_refused' }, { left: true }), ['checking', undefined, false]);
});
