// The caption computers of the two hosts, which keep them in different shapes, as one list
// on the screen, and the screen's requests as the requests of the host that has them. Pure.
import { cpus, totalmem } from 'node:os';
import type { CaptionHome } from '../host/contracts';
import type { CaptionReport, HostState } from '../host/types';
import type { CaptionComputer, CaptionMode, CaptionSetup, CaptionsView, Command } from '../shared/view';

type Observation = { id: number; reason: string; ms: number | null };
type Speed = { count: number; first: number; rest: number };
type Mac = {
  choice?: { mode: CaptionMode; order: number[] };
  routingError?: string;
  slots: ({ provider: string; origin: string; model: string; speed?: Speed } | null)[];
  threshold: number | null;
  routing?: { order: number[]; observations: Observation[] };
};
type Windows = {
  enabled: boolean;
  threshold: number | null;
  targets: { id: number; origin: string; model: string; digest: string; approved: boolean }[];
};
type CaptionState = HostState & {
  automaticCaptions?: Mac | Windows;
  captionHome?: CaptionHome;
  captionPlan?: { order: number[]; observations: Observation[] };
  captionModelLookup?: { id: number; origin: string; model: string; digest: string };
};

/** A request for the host, or one that is built from what the request before it found. */
export type HostRequest = object | ((state: HostState) => object | undefined);

/** The place of the one hosted service among the caption computers of macOS. */
const HOSTED = 3;
const LOCAL = 'http://127.0.0.1:11434';
const REASONS: Record<string, string> = {
  ready: '쓸 수 있음',
  offline: '연결되지 않음',
  timed_out: '응답이 늦음',
  slow_local: '느려서 다른 컴퓨터를 먼저 씀',
  slow_only: '느리지만 이것만 있어 씀',
  slow: '정한 시간보다 느려 건너뜀',
  no_gpu: 'GPU를 쓸 수 없음',
  changed_model: '모델을 다시 확인해야 함',
  no_vision: '사진을 볼 수 없는 모델',
  duplicate_host: '이미 있는 컴퓨터',
  self_alias: '이 컴퓨터와 같은 곳',
  discovery_busy: '다른 확인이 끝나면 다시',
};

/** Why no computer wrote a caption for a photo. */
const LOST: Record<string, string> = {
  format_long: '글이 너무 깁니다',
  format_tokens: '글이 너무 깁니다',
  format_length_limit: '글이 너무 길어 중간에 끊겼습니다',
  format_short: '글이 너무 짧습니다',
  format_repeat: '같은 문장을 되풀이합니다',
  format_charset: '영어가 아닌 글자가 섞였습니다',
  unavailable: 'NAS에서 사진 파일을 읽지 못했습니다',
  analysis_error: '사진에 사람이 있는지 확인하지 못했습니다',
  model: '캡션 컴퓨터가 답을 끝내지 못했습니다',
  incompatible: '캡션 컴퓨터의 답을 읽지 못했습니다',
  inference: '캡션 컴퓨터가 답을 끝내지 못했습니다',
  not_sent: '캡션 컴퓨터에 사진을 보내지 못했습니다',
  not_fetched: '서버에서 사진을 가져오다가 연결이 끊겼습니다',
  late: '사진을 가져오는 데 너무 오래 걸립니다',
  format_empty: '모델이 글을 쓰지 않았습니다',
  unconfirmed: '서버가 캡션을 저장하지 못했습니다',
};
const lost = (reason: string) => LOST[reason] ?? (reason.startsWith('format') ? '글이 캡션의 형식에 맞지 않습니다' : '캡션을 쓰지 못했습니다');

/** The computer answers, also when another one is taken first. */
const GOOD = new Set(['ready', 'slow_local', 'slow_only']);
/** A caption that takes longer was broken off in the middle. */
export const LONGEST = 330_000;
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

const CHANGES = ['caption-setup', 'caption-save', 'caption-remove', 'caption-limit', 'caption-check', 'caption-choice'];
export const changesCaptions = (command: Command) => CHANGES.includes(command.type);

/** What the first setup needs, once the host has looked for it. */
export function captionSetup(from: HostState): CaptionSetup | undefined {
  const { automaticCaptions, captionHome: home } = from as CaptionState;
  if (automaticCaptions || !home) return undefined;
  const state = !home.ollama ? 'captions_no_ollama' : !home.models.length ? 'captions_no_model' : !home.archive ? 'captions_no_server' : 'ready';
  return { state, models: home.models };
}

export function captionsView(state: HostState, { report, names = {}, picture, waiting: without, today }: Beside = {}, now = Date.now()): CaptionsView | undefined {
  const { given_up: givenUp = [], given_up_total: total = 0 } = report ?? {};
  const waiting = without === undefined ? undefined : Math.max(0, without - total);
  const s = state as CaptionState;
  const settings = s.automaticCaptions;
  if (!settings) return undefined;
  const mac = 'slots' in settings;
  const plan = mac ? settings.routing : s.captionPlan;
  // Only the local servers are here. A hosted service and its key stay in the old app.
  const entries = mac
    ? [0, 1, 2].map((slot) => {
        const value = settings.slots[slot];
        return value
          ? { slot, address: value.origin, model: value.model, saved: true }
          : { slot, address: '', model: '', saved: false };
      })
    : settings.targets.map((t) => ({ slot: t.id, address: t.origin, model: t.model, saved: t.approved }));
  const choice = mac ? (settings.choice ?? { mode: 'auto' as const, order: [] }) : undefined;
  const writing = report?.now && now - report.now.since < LONGEST ? report.now : undefined;
  const written = report?.done.filter((entry) => entry.reason === '') ?? [];
  const computers = entries.map((entry): CaptionComputer => {
      const host = hostOf(entry.address);
      const own = LOOPBACK.has(host);
      const given = names[entry.address];
      const last = written.filter((w) => w.slot === entry.slot && w.ms > 0).slice(0, LAST);
      const speed = mac ? settings.slots[entry.slot]?.speed : undefined;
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
      const leftOut = !!choice && ((choice.mode === 'own' && !own) || (choice.mode === 'chosen' && !choice.order.includes(entry.slot)));
      return {
        ...entry,
        name: given ?? (own ? (mac ? '이 Mac' : '이 PC') : host || `컴퓨터 ${entry.slot + 1}`),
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
        status: !entry.saved
          ? ''
          : seen
            ? (REASONS[seen.reason] ?? '확인하지 못함')
            : mac && settings.routingError
              ? '확인하지 못함'
              : '아직 확인 전',
        // The macOS host keeps at least one computer.
        removable: entry.saved && (!mac || entries.filter((e) => e.saved).length > 1),
        ...(place < 0 ? {} : { place: place + 1 }),
      };
    });
  const nameOf = (slot: number) => computers.find((computer) => computer.slot === slot)?.name ?? '';
  const shown = (sha256: string) => {
    const src = picture?.(sha256);
    return src ? { src } : {};
  };
  return {
    computers,
    ...(choice ? { mode: choice.mode } : {}),
    ...(writing ? { now: { ...shown(writing.sha256), text: writing.text, computer: nameOf(writing.slot), slot: writing.slot } } : {}),
    last: written.slice(0, SHOWN).map(({ sha256, slot, at, ms, text }) => ({ id: sha256, ...shown(sha256), text, computer: nameOf(slot), at, seconds: ms / 1000 })),
    ...(waiting === undefined ? {} : { waiting }),
    ...(today === undefined ? {} : { today }),
    given_up: givenUp.map(({ id, sha256, reason, text, at }) => ({ id, ...(sha256 ? shown(sha256) : {}), reason: lost(reason), text, at })),
    given_up_total: total,
    retrying: report?.retrying === true,
    // The program wrote its report when it last ran, and a computer may have come back since.
    stuck: report?.away === true && !writing && waiting !== 0 && !computers.some((computer) => computer.state === 'ready'),
    no_server: report?.no_server === true && waiting !== 0,
    limit: settings.threshold,
    off: !mac && !settings.enabled,
    locked: false,
    // The macOS host only reads the worker's report, so it is cheap to ask again and again.
    // The Windows host asks every computer, which takes long.
    watch: mac,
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
      return model ? autoCaptions(0, 'save', LOCAL, model, null) : undefined;
    };
    return ['caption-setup', 'caption-save'].includes(command.type) ? [{ type: 'caption-status' }, first] : [{ type: 'caption-status' }];
  }
  if (command.type === 'caption-choice') {
    // Only the program of macOS lets the owner choose. A list without a computer is no choice.
    const { mode } = command;
    if (!('slots' in settings) || (mode === 'chosen' && command.order.length === 0)) return [];
    // The hosted service is not on this screen, so it is not left out without a word. It comes last.
    const hosted = settings.slots[HOSTED] && !command.order.includes(HOSTED) ? [HOSTED] : [];
    return [{ type: 'caption-choice', choice: { mode, order: mode === 'chosen' ? [...command.order, ...hosted] : [] } }];
  }
  if ('slots' in settings) {
    // Saving the limit it already has makes the host look for the computers again.
    if (command.type === 'caption-check' || command.type === 'caption-limit') {
      const seconds = command.type === 'caption-limit' ? command.seconds : settings.threshold;
      return [autoCaptions(0, 'limit', LOCAL, 'qwen4:35b-a3b', seconds)];
    }
    if (command.type === 'caption-save')
      return [autoCaptions(command.slot, 'save', command.address, command.model, null)];
    const value = settings.slots[command.slot];
    return value ? [autoCaptions(command.slot, 'remove', value.origin, value.model, null)] : [];
  }
  if (command.type === 'caption-check') return [{ type: 'caption-recheck' }];
  const routing = (next: Windows) => ({ type: 'caption-routing', settings: next });
  if (command.type === 'caption-limit') return [routing({ ...settings, threshold: command.seconds })];
  const replaced = (from: Windows, target: Windows['targets'][number]) =>
    from.targets.map((t) => (t.id === target.id ? target : t));
  const id = command.slot;
  if (command.type === 'caption-remove') {
    // The host keeps the old list when no computer answers, so the permission is taken back
    // first with the automatic choice off, which it saves without asking any computer.
    const without = { ...settings, enabled: false, targets: replaced(settings, { id, origin: '', model: '', digest: '', approved: false }) };
    if (!settings.enabled || !without.targets.some((t) => t.approved)) return [routing(without)];
    return [routing(without), (after) => {
      const now = (after as CaptionState).automaticCaptions as Windows;
      return routing({ ...now, enabled: true });
    }];
  }
  const { address: origin, model } = command;
  // The host names the exact model first. Photos are sent only to what it found.
  return [
    { type: 'caption-model', id, origin, model },
    (after) => {
      const next = after as CaptionState;
      const found = next.captionModelLookup;
      // What the host has now, not what it had before the lookup.
      const now = next.automaticCaptions as Windows;
      return found && found.id === id && found.origin === origin && found.model === model
        ? routing({ ...now, enabled: true, targets: replaced(now, { id, origin, model, digest: found.digest, approved: true }) })
        : undefined;
    },
  ];
}

/** After a refused change the Windows host shows what it found for the refused list. */
export function captionRepair(state: HostState): object[] {
  const settings = (state as CaptionState).automaticCaptions;
  return settings && !('slots' in settings) && settings.enabled ? [{ type: 'caption-recheck' }] : [];
}
