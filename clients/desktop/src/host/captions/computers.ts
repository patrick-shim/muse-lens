// The computers that write captions, as the settings of the caption program name them. Only the
// app writes these settings, and only the program sends photos to what they name.
import { existsSync } from 'node:fs';
import { totalmem } from 'node:os';
import { dirname, join } from 'node:path';
import { createHash } from 'node:crypto';
import { spawn } from 'node:child_process';
import {
  type AutoCommand,
  type AutoCaptionState,
  type AutoChoice,
  type AutoTarget,
  type CaptionHome,
} from '../base/contracts';
import { modelName, type Chosen } from '../base/chosen';
import { exact, object, uuid, ClientFault } from '../base/protocol';
import type { PrivateFiles } from '../base/system';

/** The caption program of one data folder. */
export interface CaptionPlace {
  root: string;
  files: PrivateFiles;
  /** The path of the program in its folder. */
  program: string;
}

class ConnectionUnavailable extends Error {}

function invalid(): never {
  throw new ClientFault('configuration');
}
const digest = (s: unknown): s is string => typeof s === 'string' && /^[0-9a-f]{64}$/.test(s);
const account = (t: AutoTarget) =>
  createHash('sha256').update([t.provider, t.origin, t.model].join('\n')).digest('hex');
const local = (s: string) => ['127.0.0.1', '[::1]'].includes(new URL(s).hostname);
const consent = (t: AutoTarget, id: string) => (local(t.origin) ? null : account(t) + '/' + id);
const file = (root: string) => join(root, 'Captions', 'config.json');
function target(o: Record<string, unknown>): AutoTarget {
  const { provider, model, origin } = o;
  if (
    (provider !== 'ollama' &&
      provider !== 'openai' &&
      provider !== 'open_ai_compatible' &&
      provider !== 'foundry' &&
      provider !== 'claude') ||
    !modelName(model) ||
    typeof origin !== 'string' ||
    origin.length > 1500
  )
    invalid();
  let url: URL;
  try {
    url = new URL(origin);
  } catch {
    invalid();
  }
  if (
    url.username ||
    url.password ||
    url.search ||
    url.hash ||
    origin.includes('?') ||
    origin.includes('#') ||
    !(
      url.protocol === 'https:' ||
      (url.protocol === 'http:' &&
        (local(origin) ||
          (/^(10\.|192\.168\.|172\.(1[6-9]|2[0-9]|3[01])\.)/.test(url.hostname) &&
            /^\d+\.\d+\.\d+\.\d+$/.test(url.hostname))))
    ) ||
    (provider === 'ollama'
      ? origin !== url.origin || /cloud/i.test(model)
      : origin !== url.href ||
        !origin.endsWith(provider === 'claude' ? '/messages' : '/chat/completions'))
  )
    invalid();
  return { provider, model, origin };
}
export function autoCommand(raw: unknown): AutoCommand {
  const c = object(raw);
  exact(c, [
    'type',
    'action',
    'provider',
    'origin',
    'model',
    'approved',
    'key',
    'reuse',
    'slot',
    'threshold',
  ]);
  const t = target(c);
  const { type, action, approved, key, reuse, slot, threshold } = c;
  if (
    typeof slot !== 'number' ||
    !Number.isInteger(slot) ||
    slot < 1 ||
    slot > 4 ||
    (threshold !== null &&
      (typeof threshold !== 'number' ||
        !Number.isInteger(threshold) ||
        threshold < 1 ||
        threshold > 300))
  )
    invalid();
  if (action === 'remove' || action === 'limit') {
    if (
      type !== 'auto-captions' ||
      key !== '' ||
      reuse !== false ||
      approved !== false ||
      (action === 'limit' && slot !== 1)
    )
      invalid();
    return { type, action, ...t, key, reuse, approved, slot, threshold };
  }
  if ((slot === 4) !== (t.provider !== 'ollama')) invalid();
  if (
    type !== 'auto-captions' ||
    (action !== 'save' && action !== 'test') ||
    typeof approved !== 'boolean' ||
    typeof reuse !== 'boolean' ||
    typeof key !== 'string' ||
    !/^([!-~]{0,4096})$/.test(key) ||
    ((key || reuse) && !local(t.origin) && t.origin.startsWith('http:')) ||
    (key && reuse) ||
    (t.provider === 'ollama' && (key || reuse)) ||
    ((t.provider === 'foundry' || t.provider === 'openai' || t.provider === 'claude') &&
      !key &&
      !reuse) ||
    (action === 'save' && !local(t.origin) && !approved)
  )
    invalid();
  return { type, action, ...t, approved, key, reuse, slot, threshold };
}
function savedSlot(raw: unknown, index: number) {
  const saved = object(raw);
  exact(saved, ['archive', 'provider', 'origin', 'model', 'digest', 'approved', 'keyed']);
  const t = target(saved);
  const { archive, digest: id, approved = null, keyed = false } = saved;
  if (
    !uuid(archive) ||
    !digest(id) ||
    approved !== consent(t, id) ||
    typeof keyed !== 'boolean' ||
    (index === 3) !== (t.provider !== 'ollama') ||
    (t.provider === 'ollama' ? keyed : id !== account(t))
  )
    invalid();
  return { archive, ...t, digest: id, keyed, approved };
}
const modes = ['auto', 'own', 'chosen'] as const;
function choiceOf(raw: unknown): AutoChoice {
  const value = object(raw);
  exact(value, ['mode', 'order']);
  const { order } = value;
  const mode = modes.find((known) => known === value['mode']);
  if (
    !mode ||
    !Array.isArray(order) ||
    !order.every((slot) => Number.isInteger(slot) && slot >= 0 && slot <= 3) ||
    new Set(order).size !== order.length ||
    (mode === 'chosen' && !order.length)
  )
    invalid();
  return { mode, order };
}
/** The request to use other computers or another order. Slots count from zero. */
export function choiceCommand(raw: unknown): { type: 'caption-choice'; choice: AutoChoice } {
  const c = object(raw);
  exact(c, ['type', 'choice']);
  return { type: 'caption-choice', choice: choiceOf(c['choice']) };
}
export function chooseCaptions(place: CaptionPlace, choice: AutoChoice): void {
  const current = settings(place);
  if (choice.order.some((slot) => !current.slots[slot])) invalid();
  place.files.write(file(place.root), { ...current, choice }, 16384);
}
function settings({ root, files }: CaptionPlace) {
  const saved = object(files.read(file(root), 16384));
  // The owner's own choice of computers is left out until there is one.
  exact(saved, ['slots', 'threshold', ...('choice' in saved ? ['choice'] : [])]);
  const { slots, threshold } = saved;
  const choice = 'choice' in saved && saved['choice'] !== null ? choiceOf(saved['choice']) : undefined;
  if (
    !Array.isArray(slots) ||
    slots.length !== 4 ||
    !slots.some((x) => x !== null) ||
    (threshold !== null &&
      (typeof threshold !== 'number' ||
        !Number.isInteger(threshold) ||
        threshold < 1 ||
        threshold > 300))
  )
    invalid();
  const items = slots.map((x, i) => (x === null ? null : savedSlot(x, i)));
  if (
    items.some(
      (x, i) =>
        x &&
        (x.archive !== items.find((s) => s !== null)?.archive ||
          items.slice(0, i).some((previous) => previous && account(previous) === account(x))),
    )
  )
    invalid();
  return { slots: items, threshold, ...(choice ? { choice } : {}) };
}
/** Nobody ever saved a computer. Settings that cannot be read are something else. */
export const isNew = (root: string) => !existsSync(file(root));

/** A model that needs more of the memory leaves too little for the rest. */
const ROOM = 0.7;

/**
 * What a program beside the app writes until it ends well. The time limit is not the one of `spawn`:
 * Node keeps that one, and with it the app, when Windows cannot start the program at all.
 */
function ran(program: string, words: string[], { within, most = 65_536, input }: { within: number; most?: number; input?: string }): Promise<string> {
  return new Promise((resolve, reject) => {
    const child = spawn(program, words, { windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'] });
    const late = setTimeout(() => child.kill(), within);
    const fail = () => {
      clearTimeout(late);
      reject(new ClientFault('unavailable'));
    };
    let out = '';
    child.stdout.on('data', (more: Buffer) => {
      out += more.toString();
      if (out.length > most) child.kill();
    });
    child.once('error', fail);
    child.once('close', (code) => {
      clearTimeout(late);
      if (code === 0 && out.length <= most) resolve(out);
      else fail();
    });
    child.stdin.on('error', input === undefined ? () => {} : fail);
    child.stdin.end(input);
  });
}
/** One line of JSON from `muselens-engine caption-home`. */
const askEngine = async (engine: string, words: string[]) =>
  object(JSON.parse(await ran(engine, ['caption-home', ...words], { within: 60_000 })));

export async function captionHome(root: string, engine: string, { ollama_address: address, caption_model: favorite }: Chosen, memory = totalmem()): Promise<CaptionHome> {
  const { archive, trouble, ollama, models } = await askEngine(engine, [root, 'look', address]);
  if (!Array.isArray(models)) invalid();
  const all = models
    .map((entry) => object(entry))
    .filter((m): m is { name: string; bytes: number } => modelName(m['name']) && typeof m['bytes'] === 'number')
    .sort((a, b) => b.bytes - a.bytes);
  const fits = (m: { bytes: number }) => m.bytes <= memory * ROOM;
  // The largest one that fits sees best. One that does not fit is better than none.
  const order = [...all.filter(fits), ...all.filter((m) => !fits(m)).reverse()];
  const first = order.findIndex((m) => m.name === favorite && fits(m));
  if (first > 0) order.unshift(...order.splice(first, 1));
  return { ...(uuid(archive) ? { archive } : {}), ...(trouble === 'files_unreadable' ? { trouble } : {}), ollama: ollama === true, address, models: order.map((m) => m.name) };
}

/** The system starts the program now, unless it runs already, and from now on. False when it does not start. */
export async function keepCaptions(root: string, engine: string): Promise<boolean> {
  const { why, starts } = await askEngine(engine, [root, 'keep']);
  if (typeof why === 'string') throw new Error(`The caption program is not kept running: ${why}`);
  return starts !== false;
}

export function readAutomatic(place: CaptionPlace): AutoCaptionState | undefined {
  const { root, files } = place;
  try {
    const cfg = settings(place);
    const current: AutoCaptionState = {
      threshold: cfg.threshold,
      ...(cfg.choice ? { choice: cfg.choice } : {}),
      slots: cfg.slots.map((s, i) => {
        if (!s) return null;
        const value = { ...target(s), keyed: s.keyed };
        try {
          const stats = object(
            files.read(join(root, 'Captions', 'speed-' + (i + 1) + '.json'), 2048),
          );
          const { count, first, rest, at } = object(stats['speed']);
          if (
            stats['route'] === account(s) + '/' + s.digest &&
            typeof count === 'number' &&
            count > 0 &&
            typeof first === 'number' &&
            typeof rest === 'number' &&
            typeof at === 'number'
          )
            return { ...value, speed: { count, first, rest, at } };
        } catch {
          /*No successful inference yet.*/
        }
        return value;
      }),
    };
    try {
      const v = object(files.read(join(root, 'Captions', 'worker.json'), 4096));
      const t = target(v);
      const { state, at, digest: id, reason } = v;
      if (
        typeof state === 'string' &&
        ['processing', 'saved', 'deferred', 'review', 'unavailable'].includes(state) &&
        typeof at === 'number' &&
        Number.isSafeInteger(at)
      ) {
        current.worker = {
          ...t,
          state,
          at,
          reason: typeof reason === 'string' ? reason : '',
          matches: cfg.slots.some((s) => s && account(s) === account(t) && s.digest === id),
        };
      }
    } catch {
      /* Report follows first dispatch. */
    }
    const cached = discovered.get(root);
    if (cached?.signature === JSON.stringify(cfg)) current.routing = cached.routing;
    if (discoveryErrors.get(root) === JSON.stringify(cfg))
      current.routingError =
        'Device selection unavailable. Check installation and test the saved servers.';
    return current;
  } catch {
    return undefined;
  }
}
const discovered = new Map<
  string,
  { signature: string; routing: NonNullable<AutoCaptionState['routing']> }
>();
const discoveryErrors = new Map<string, string>();
const discoveryFlights = new Map<string, Promise<void>>();
export function discoverAutomatic(place: CaptionPlace, refresh = false): Promise<void> {
  const { root } = place;
  const running = discoveryFlights.get(root);
  if (running)
    return running
      .catch(() => {})
      .then(() => {
        if (refresh) return discoverAutomatic(place);
        const signature = JSON.stringify(settings(place));
        if (
          discovered.get(root)?.signature === signature ||
          discoveryErrors.get(root) === signature
        )
          return;
        return discoverAutomatic(place);
      });
  const flight = (async () => {
    const signature = JSON.stringify(settings(place));
    discoveryErrors.delete(root);
    try {
      const output = await ran(place.program, ['--discover'], { within: 80_000, most: 16_384 });
      const raw = object(JSON.parse(output));
      const { order, observations } = raw;
      if (
        !Array.isArray(order) ||
        order.length > 3 ||
        !order.every((x) => Number.isInteger(x) && x >= 0 && x < 3) ||
        new Set(order).size !== order.length ||
        !Array.isArray(observations) ||
        observations.length > 3
      )
        invalid();
      const checked = observations.map((value) => {
        const o = object(value);
        const { id, local, reason, ms } = o;
        if (
          typeof id !== 'number' ||
          !Number.isInteger(id) ||
          id < 0 ||
          id > 2 ||
          typeof local !== 'boolean' ||
          typeof reason !== 'string' ||
          reason.length > 240 ||
          (ms !== null && (typeof ms !== 'number' || !Number.isSafeInteger(ms) || ms < 0))
        )
          invalid();
        return { id, local, reason, ms };
      });
      // Another check was still running. That tells nothing about the computers.
      const busy = checked.length > 0 && checked.every((o) => o.reason === 'discovery_busy');
      if (busy && discovered.get(root)?.signature === signature) return;
      if (JSON.stringify(settings(place)) === signature)
        discovered.set(root, { signature, routing: { order, observations: checked } });
    } catch (error) {
      if (JSON.stringify(settings(place)) === signature) {
        discovered.delete(root);
        discoveryErrors.set(root, signature);
      }
      throw error;
    }
  })();
  discoveryFlights.set(root, flight);
  void flight.finally(() => discoveryFlights.delete(root)).catch(() => {});
  return flight;
}
async function request(url: string, body?: object) {
  const res = await fetch(url, {
    redirect: 'error',
    signal: AbortSignal.timeout(12000),
    ...(body
      ? {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(body),
        }
      : {}),
  }).catch(() => {
    throw new ConnectionUnavailable();
  });
  if (!res.ok || !res.body) throw new ClientFault('unavailable');
  const reader = res.body.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > 4194304) {
      await reader.cancel();
      throw new ClientFault('protocol');
    }
    chunks.push(value);
  }
  return object(JSON.parse(Buffer.concat(chunks).toString('utf8')));
}
async function helper(
  { program }: CaptionPlace,
  mode: '--store-key' | '--test-route',
  cfg: object,
  key: string,
) {
  await ran(program, [mode], { within: 45_000, input: JSON.stringify([cfg, key]) });
}
/** `archive` is whose photos they are. Only the first computer needs it. */
export async function configureAutomatic(place: CaptionPlace, raw: AutoCommand, archive?: string) {
  const { root, files } = place;
  const c = autoCommand(raw);
  // The first computer begins the settings.
  const begins = isNew(root) && c.action === 'save' && uuid(archive);
  const read = (): ReturnType<typeof settings> =>
    begins && isNew(root) ? { slots: [null, null, null, null], threshold: null } : settings(place);
  const current = read();
  const old = current.slots[c.slot - 1];
  if (c.reuse && (!old?.keyed || account(c) !== account(old))) invalid();
  if (c.action === 'limit' || c.action === 'remove') {
    if (c.action === 'limit') current.threshold = c.threshold;
    else {
      if (current.slots.filter(Boolean).length === 1 && old) invalid();
      current.slots[c.slot - 1] = null;
      if (current.choice) {
        const order = current.choice.order.filter((slot) => slot !== c.slot - 1);
        const mode = order.length || current.choice.mode !== 'chosen' ? current.choice.mode : 'auto';
        current.choice = { mode, order };
      }
    }
    files.write(file(root), current, 16384);
    return { ok: true, names: [] as string[], message: 'Automatic caption settings saved.' };
  }
  if (current.slots.some((s, i) => s && i !== c.slot - 1 && account(s) === account(c))) invalid();
  let names: string[] = [];
  let id = account(c);
  if (c.provider === 'ollama') {
    try {
      const entries = (await request(c.origin + '/api/tags'))['models'];
      if (!Array.isArray(entries)) invalid();
      const models = new Map<string, string>();
      for (const entry of entries) {
        const m = object(entry);
        if (
          modelName(m['name']) &&
          !/cloud/i.test(m['name']) &&
          digest(m['digest']) &&
          m['remote_host'] == null &&
          m['remote_model'] == null
        )
          models.set(m['name'], m['digest']);
      }
      names = [...models.keys()].slice(0, 128);
      const selected = models.get(c.model);
      if (!selected)
        return {
          ok: false,
          names,
          message: 'Server connected. Choose an installed local model and test again.',
        };
      id = selected;
      const info = await request(c.origin + '/api/show', { model: c.model });
      if (
        info['remote_host'] != null ||
        info['remote_model'] != null ||
        !Array.isArray(info['capabilities']) ||
        !info['capabilities'].includes('vision')
      )
        return {
          ok: false,
          names,
          message: 'Choose an installed vision model. Cloud models are disabled.',
        };
    } catch (error) {
      if (
        !(error instanceof ConnectionUnavailable) ||
        c.action !== 'save' ||
        local(c.origin) ||
        !old ||
        account(old) !== account(c)
      )
        throw error;
      // Only retain an existing approved pin. A failed probe never creates or
      // changes an identity, and Test must still report the connection failure.
      if (JSON.stringify(settings(place)) !== JSON.stringify(current)) invalid();
      return {
        ok: true,
        names: [old.model],
        message:
          'Server unavailable. Existing verified identity retained; the worker will check it before sending a photo.',
      };
    }
  }
  const cfg = {
    archive: current.slots.find((s) => s !== null)?.archive ?? archive!,
    ...target(c),
    digest: id,
    keyed: !!c.key || c.reuse,
    approved: consent(c, id),
  };
  if (c.action === 'test') {
    if (c.provider !== 'ollama') await helper(place, '--test-route', cfg, c.key);
    return {
      ok: true,
      names,
      message:
        c.provider === 'ollama'
          ? 'Connected. Vision model verified. No image sent.'
          : 'Vision test passed using a sample image.',
    };
  }
  if (JSON.stringify(read()) !== JSON.stringify(current)) invalid();
  if (begins) files.directory(dirname(file(root)), true);
  if (c.key) await helper(place, '--store-key', cfg, c.key);
  current.slots[c.slot - 1] = cfg;
  files.write(file(root), current, 16384);
  return {
    ok: true,
    names,
    message: 'Automatic captions saved. Changes apply on the next worker pass.',
  };
}
