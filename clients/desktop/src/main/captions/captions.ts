// The caption computers of the host as a list on the screen, and the screen's requests as those
// of the host. Pure.
import { cpus, totalmem } from 'node:os';
import { unwritten } from '../../../../../ui/src/words/words';
import { unchosen } from '../../host/base/chosen';
import type { CaptionHome } from '../../host/base/contracts';
import type { CaptionReport, HostState } from '../../host/base/types';
import { LONGEST_CAPTION } from '../../host/captions/program';
import { captionUse } from './caption-use';
import type { CaptionComputer, CaptionMode, CaptionSetup, CaptionsView, Command } from '../../shared/view';
import { say } from '../../shared/words/say';

type Observation = { id: number; reason: string; ms: number | null };
type Speed = { count: number; first: number; rest: number };
type Settings = {
  choice?: { mode: CaptionMode; order: number[] };
  routingError?: string;
  slots: ({ provider: string; origin: string; model: string; speed?: Speed } | null)[];
  threshold: number | null;
  routing?: { order: number[]; observations: Observation[] };
};
type CaptionState = HostState & {
  automaticCaptions?: Settings;
  captionHome?: CaptionHome;
};

/** A request for the host, or one that is built from what the request before it found. */
export type HostRequest = object | ((state: HostState) => object | undefined);

/** The place of the one hosted service among the caption computers. */
const HOSTED = 3;
const hereName = () => (process.platform === 'win32' ? say('This PC') : say('This Mac'));
const reasons = (model: string): Record<string, string> => ({
  ready: say('Can be used'),
  offline: say('Cannot be connected'),
  timed_out: say('Answers too late'),
  slow_local: say('Slow, so others are used first'),
  slow_only: say('Slow, but the only one there'),
  slow: say('Left out, as it is slower than the time set'),
  no_gpu: say('No GPU can be used'),
  changed_model: say('The model {model} has changed, so save it again', { model }),
  missing_model: say('Ollama has no model {model}', { model }),
  service_error: say('Ollama answered with an error'),
  invalid_response: say('The answer of Ollama could not be read'),
  no_vision: say('This model cannot see photos'),
  duplicate_host: say('There already as another computer'),
  self_alias: say('The same as this computer'),
  discovery_busy: say('Again once the other check has ended'),
});

/** The computer answers, also when another one is taken first. */
const GOOD = new Set(['ready', 'slow_local', 'slow_only']);
/** The speed is told from this many of the last captions. */
const LAST = 10;
const SHOWN = 6;

const mean = (values: number[]) => values.reduce((sum, value) => sum + value, 0) / values.length;
const LOOPBACK = new Set(['127.0.0.1', 'localhost', '[::1]']);
function hostOf(address: string) {
  try {
    return new URL(address).hostname;
  } catch {
    return address;
  }
}
/** Each app means another computer by such an address. */
export const isThisComputer = (address: string) => LOOPBACK.has(hostOf(address));
const chip = `${(cpus()[0]?.model ?? '').replace(/^Apple /, '').replace(/ @.*|\((R|TM)\)/g, '')} ${Math.round(totalmem() / 1024 ** 3)}GB`.trim();

/** What is known beside the host. */
export type Beside = {
  report?: CaptionReport | undefined;
  /** Names that the owner gave, by address. */
  names?: Readonly<Record<string, string>>;
  picture?: (sha256: string) => string | undefined;
  waiting?: number | undefined;
  today?: number | undefined;
};

/** After these the list is another one, and the server hears of it. */
const KEPT = ['caption-setup', 'caption-save', 'caption-remove', 'caption-limit', 'caption-choice'];
export const keepsCaptions = (command: Command) => KEPT.includes(command.type);
const CHANGES = [...KEPT, 'caption-check'];
export const changesCaptions = (command: Command) => CHANGES.includes(command.type);

/** What the first setup needs, once the host has looked for it. */
export function captionSetup(from: HostState): CaptionSetup | undefined {
  const { automaticCaptions, captionHome: home } = from as CaptionState;
  if (automaticCaptions || !home) return undefined;
  const state = home.trouble ? home.trouble : !home.ollama ? 'captions_no_ollama' : !home.models.length ? 'captions_no_model' : !home.archive ? 'captions_no_server' : 'ready';
  return { state, models: home.models };
}

export function captionsView(state: HostState, { report, names = {}, picture, waiting: without, today }: Beside = {}, now = Date.now()): CaptionsView | undefined {
  const { given_up: givenUp = [], given_up_total: total = 0 } = report ?? {};
  const waiting = without === undefined ? undefined : Math.max(0, without - (report?.given_up_without ?? total));
  const s = state as CaptionState;
  const settings = s.automaticCaptions;
  if (!settings) return undefined;
  const plan = settings.routing;
  // Only the local servers are here. A hosted service and its key are not on this screen.
  const entries = [0, 1, 2].map((slot) => {
    const value = settings.slots[slot];
    return value
      ? { slot, address: value.origin, model: value.model, saved: true }
      : { slot, address: '', model: '', saved: false };
  });
  const choice = settings.choice ?? { mode: 'auto' as const, order: [] };
  const writing = report?.now && now - report.now.since < LONGEST_CAPTION ? report.now : undefined;
  const written = report?.done.filter((entry) => entry.reason === '') ?? [];
  const computers = entries.map((entry): CaptionComputer => {
      const host = hostOf(entry.address);
      const own = LOOPBACK.has(host);
      const given = names[entry.address];
      const last = written.filter((w) => w.slot === entry.slot && w.ms > 0).slice(0, LAST);
      const speed = settings.slots[entry.slot]?.speed;
      const seen = entry.saved ? plan?.observations.find((o) => o.id === entry.slot) : undefined;
      const place = entry.saved ? (plan?.order.indexOf(entry.slot) ?? -1) : -1;
      const seconds =
        last.length > 0
          ? mean(last.map((w) => w.ms)) / 1000
          : speed && speed.count > 0
            ? (speed.count > 1 ? speed.rest / (speed.count - 1) : speed.first) / 1000
            : seen?.ms
              ? seen.ms / 1000
              : undefined;
      const leftOut = (choice.mode === 'own' && !own) || (choice.mode === 'chosen' && !choice.order.includes(entry.slot));
      return {
        ...entry,
        name: given ?? (own ? hereName() : host || say('Computer {number}', { number: entry.slot + 1 })),
        detail: own ? chip : given ? host : entry.model,
        own,
        state: !entry.saved
          ? 'unknown'
          : writing?.slot === entry.slot
            ? 'using'
            : leftOut
              ? 'left_out'
              : !seen
                ? 'unknown'
                : seen.reason === 'discovery_busy'
                  ? 'unknown'
                : GOOD.has(seen.reason)
                  ? 'ready'
                  : seen.reason === 'slow'
                    ? 'left_out'
                    : 'away',
        ...(seconds === undefined ? {} : { seconds }),
        ...(seen?.reason === 'slow_local' ? { slow: true as const } : {}),
        status: !entry.saved
          ? ''
          : seen
            ? (reasons(entry.model)[seen.reason] ?? say('Could not be checked'))
            : settings.routingError
              ? say('Could not be checked')
              : say('Still to be checked'),
        // The host keeps at least one computer.
        removable: entry.saved && entries.filter((e) => e.saved).length > 1,
        ...(place < 0 ? {} : { place: place + 1 }),
      };
    });
  const nameOf = (slot: number) => computers.find((computer) => computer.slot === slot)?.name ?? '';
  const shown = (sha256: string) => {
    const src = picture?.(sha256);
    return src ? { src } : {};
  };
  const noServer = report?.no_server === true && waiting !== 0;
  const halted = report?.refused && !writing && waiting !== 0 ? 'captions_not_started' : noServer && (report.server_unread ? 'server_unread' : 'captions_no_server');
  const use = captionUse({ computers: computers.filter(({ saved }) => saved), choice, writing: writing?.slot, waiting, halted });
  return {
    ...(use ? { use } : {}),
    computers,
    mode: choice.mode,
    ...(writing ? { now: { ...shown(writing.sha256), text: writing.text, computer: nameOf(writing.slot), slot: writing.slot } } : {}),
    last: written.slice(0, SHOWN).map(({ sha256, slot, at, ms, text }) => ({ id: sha256, ...shown(sha256), text, computer: nameOf(slot), at, seconds: ms / 1000 })),
    ...(waiting === undefined ? {} : { waiting }),
    ...(today === undefined ? {} : { today }),
    given_up: givenUp.map(({ id, sha256, reason, text, at }) => ({ id, ...(sha256 ? shown(sha256) : {}), reason: unwritten(reason), text, at })),
    given_up_total: total,
    retrying: report?.retrying === true,
    // The program wrote its report when it last ran, and a computer may have come back since.
    stuck: report?.away === true && !writing && waiting !== 0 && !computers.some((computer) => computer.state === 'ready'),
    halted,
    limit: settings.threshold,
    locked: false,
  };
}

const autoCaptions = (slot: number, action: 'save' | 'remove' | 'limit', origin: string, model: string, threshold: number | null) => ({
  type: 'auto-captions',
  action,
  provider: 'ollama',
  origin,
  model,
  approved: action === 'save',
  key: '',
  reuse: false,
  slot: slot + 1,
  threshold,
});

/** The local computers of the host by their address. Its hosted service stays out of every list. */
export function captionList(state: HostState) {
  const settings = (state as CaptionState).automaticCaptions;
  if (!settings) return undefined;
  const places = settings.slots.slice(0, HOSTED);
  const computers = places.flatMap((value, slot) =>
    // The program leaves a computer out that is there twice, and so does the list.
    value && places.findIndex((one) => one?.origin === value.origin) === slot ? [{ slot, address: value.origin, model: value.model }] : []);
  const free = places.flatMap((value, slot) => (value ? [] : [slot]));
  const { mode, order } = settings.choice ?? { mode: 'auto' as const, order: [] };
  return { computers, free, mode, order: order.flatMap((slot) => computers.find((one) => one.slot === slot)?.address ?? []), limit: settings.threshold };
}

/** The host has told its caption settings. */
export const readsCaptions = (state: HostState) => Boolean((state as CaptionState).automaticCaptions);

type Change = Extract<Command, { type: `caption-${'setup' | 'save' | 'remove' | 'limit' | 'check' | 'refresh' | 'choice'}` }>;

export function captionRequests(state: HostState, command: Change): HostRequest[] {
  const s = state as CaptionState;
  const settings = s.automaticCaptions;
  if (command.type === 'caption-refresh' || (settings && command.type === 'caption-setup')) return [{ type: 'caption-status' }];
  if (!settings || command.type === 'caption-setup') {
    // The first computer begins the settings. The host looks first for what is here.
    const first = (after: HostState) => {
      const { captionHome: home } = after as CaptionState;
      if (readsCaptions(after) || !home?.archive) return undefined;
      if (command.type === 'caption-save') return autoCaptions(command.slot, 'save', command.address, command.model, null);
      const model = command.type === 'caption-setup' ? (command.model ?? home.models[0]) : undefined;
      return model ? autoCaptions(0, 'save', home.address, model, null) : undefined;
    };
    return ['caption-setup', 'caption-save'].includes(command.type) ? [{ type: 'caption-status' }, first] : [{ type: 'caption-status' }];
  }
  if (command.type === 'caption-choice') {
    // A list without a computer is no choice.
    const { mode } = command;
    if (mode === 'chosen' && command.order.length === 0) return [];
    // The hosted service is not on this screen, so it is not left out without a word. It comes last.
    const hosted = settings.slots[HOSTED] && !command.order.includes(HOSTED) ? [HOSTED] : [];
    return [{ type: 'caption-choice', choice: { mode, order: mode === 'chosen' ? [...command.order, ...hosted] : [] } }];
  }
  // Saving the limit it already has makes the host look for the computers again.
  if (command.type === 'caption-check' || command.type === 'caption-limit') {
    const seconds = command.type === 'caption-limit' ? command.seconds : settings.threshold;
    // It is of all computers, so which one is named does not matter.
    return [autoCaptions(0, 'limit', unchosen.ollama_address, unchosen.caption_model, seconds)];
  }
  if (command.type === 'caption-save') return [autoCaptions(command.slot, 'save', command.address, command.model, null)];
  const value = settings.slots[command.slot];
  return value ? [autoCaptions(command.slot, 'remove', value.origin, value.model, null)] : [];
}
