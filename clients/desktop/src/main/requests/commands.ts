// The one place where a request of the screen is checked before it reaches a backend.
import type { Every } from '../../../../../server/generated/web-v1';
import { LANGUAGES } from '../../../../../ui/src/words/language';
import { KEEP_MB, LOG_LEVELS, MINUTES, MOST_CHOSEN, MOST_SETS, SERVER_SCREENS, type Command, type ProfileRequest } from '../../shared/view';

const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;
/** The last time that a date can hold. */
const LATEST = 8.64e15;
const oneOf = <T extends string | number>(value: unknown, allowed: readonly T[]): value is T =>
  (allowed as readonly unknown[]).includes(value);
const number = (value: unknown, min: number, max: number): value is number =>
  typeof value === 'number' && Number.isFinite(value) && value >= min && value <= max;
const name = (value: unknown): value is string =>
  typeof value === 'string' && value.length > 0 && value.length <= 64;

/** The name of a model that writes captions. */
const caption = (value: unknown): value is string => typeof value === 'string' && /^[^\s]{1,128}$/.test(value);

const PROFILE_PATHS: Record<ProfileRequest['method'], RegExp> = {
  GET: /^(\?[\w=&%+.*-]{0,1000}|\/[1-9]\d{0,15}\/skipped(\?cursor=\d{1,19})?)?$/,
  POST: /^(\/[1-9]\d{0,15}\/(pause|resume|archive|restore|priority|skipped\/retry))?$/,
  PUT: /^\/[1-9]\d{0,15}$/,
};

/** A request about the profiles of the server. The engine checks it once more. */
export function parseProfileRequest(value: unknown): ProfileRequest | undefined {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return undefined;
  const { method, path, body, ...rest } = value as Record<string, unknown>;
  if (Object.keys(rest).length || !oneOf(method, ['GET', 'POST', 'PUT'] as const)) return undefined;
  if (typeof path !== 'string' || !PROFILE_PATHS[method].test(path)) return undefined;
  if (method === 'GET') return body === undefined ? { method, path } : undefined;
  if (typeof body !== 'object' || body === null || Array.isArray(body)) return undefined;
  if (JSON.stringify(body).length > 4096) return undefined;
  return { method, path, body: body as Record<string, unknown> };
}

type Input = Record<string, unknown>;
type Kind = Command['type'];
const whole = (value: unknown, min: number, max: number): value is number => Number.isInteger(value) && number(value, min, max);
const text = (value: unknown, longest: number): value is string => typeof value === 'string' && value.length <= longest;
/** Nothing is there beside the type but these. */
const only = (input: Input, ...expected: string[]) => Object.keys(input).sort().join() === ['type', ...expected].sort().join();
/** Names of profiles, each of them once. */
const some = (list: unknown): list is string[] => Array.isArray(list) && list.every(name) && new Set(list).size === list.length;
const RHYTHMS: readonly Every[] = ['week', 'two_weeks', 'month'];
/** A set as the owner saw it. */
const isSet = (value: unknown): value is { names: string[]; every: Every } => {
  if (typeof value !== 'object' || value === null) return false;
  const { names, every, ...rest } = value as Input;
  return !Object.keys(rest).length && some(names) && oneOf(every, RHYTHMS);
};

const bare = <T extends Kind>(input: Input, type: T) => (only(input) ? { type } : undefined);
const onOff = <T extends Kind>(input: Input, type: T) => (only(input, 'on') && typeof input['on'] === 'boolean' ? { type, on: input['on'] } : undefined);
const named = <T extends Kind>(input: Input, type: T) => (only(input, 'name') && name(input['name']) ? { type, name: input['name'] } : undefined);

/** What each request has to look like. One without its line here does not compile. */
const CHECKS: { readonly [T in Kind]: (input: Input, type: T) => Command | undefined } = {
  pause: bare,
  stop: bare,
  resume: bare,
  collect: bare,
  'cancel-wait': bare,
  'open-instagram': bare,
  'close-instagram': bare,
  dismiss: bare,
  'files-seen': bare,
  'enroll-stop': bare,
  'all-profiles': bare,
  retry: bare,
  'check-connection': bare,
  'update-now': bare,
  'update-look': bare,
  report: bare,
  'caption-check': bare,
  'count-anew': bare,
  disconnect: bare,
  'caption-refresh': bare,
  'photo-trial-stop': bare,
  // `confirmed` is never taken from a request: see control.ts.
  'switch-account': bare,
  'auto-resume': onOff,
  notify: onOff,
  ticker: onOff,
  'start-minimized': onOff,
  'detailed-tracing': onOff,
  'select-profile': named,
  'switch-profile': named,
  'collect-chosen': (input, type) => {
    const { names, switch: over } = input;
    if (!only(input, 'names', ...(over === undefined ? [] : ['switch'])) || (over !== undefined && over !== true)) return undefined;
    if (!Array.isArray(names) || !names.length || !names.every(name) || new Set(names).size !== names.length) return undefined;
    return { type, names, ...(over ? { switch: over } : {}) };
  },
  'change-chosen': (input, type) => {
    const { names, was } = input;
    return only(input, 'names', 'was') && some(names) && some(was) && names.length <= MOST_CHOSEN ? { type, names, was } : undefined;
  },
  schedule: (input, type) => {
    const { names, every, set, take, computer, was } = input;
    if (set !== undefined && !(typeof set === 'number' && Number.isInteger(set) && set > 0 && set <= MOST_SETS)) return undefined;
    if (!only(input, 'names', 'every', ...(set === undefined ? [] : ['set']), ...(take === undefined ? [] : ['take']), ...(computer === undefined ? [] : ['computer']), ...(was === undefined ? [] : ['was'])) || !oneOf(every, RHYTHMS)) return undefined;
    if (computer !== undefined && !(typeof computer === 'string' && UUID.test(computer) && set !== undefined)) return undefined;
    if (was !== undefined && !isSet(was)) return undefined;
    if (!some(names) || (take !== undefined && !(some(take) && take.every((one) => names.includes(one))))) return undefined;
    return { type, names, every, ...(set === undefined ? {} : { set }), ...(take ? { take } : {}), ...(computer === undefined ? {} : { computer }), ...(was === undefined ? {} : { was }) };
  },
  'schedule-left': (input, type) => {
    const { computer, set, take } = input;
    if (!only(input, 'computer', 'set', 'take') || typeof computer !== 'string' || !UUID.test(computer) || typeof take !== 'boolean') return undefined;
    return typeof set === 'number' && Number.isInteger(set) && set > 0 && set <= MOST_SETS ? { type, computer, set, take } : undefined;
  },
  'server-screen': (input, type) => {
    const { screen } = input;
    return only(input, 'screen') && oneOf(screen, SERVER_SCREENS) ? { type, screen } : undefined;
  },
  language: (input, type) => {
    const { language } = input;
    return only(input, 'language') && oneOf(language, LANGUAGES) ? { type, language } : undefined;
  },
  theme: (input, type) => {
    const { theme } = input;
    return only(input, 'theme') && oneOf(theme, ['system', 'light', 'dark'] as const) ? { type, theme } : undefined;
  },
  'log-sending': (input, type) => {
    const { on, level, keep_mb } = input;
    const wished = { ...(on === undefined ? {} : { on }), ...(level === undefined ? {} : { level }), ...(keep_mb === undefined ? {} : { keep_mb }) };
    if (!Object.keys(wished).length || !only(input, ...Object.keys(wished))) return undefined;
    if ((on !== undefined && typeof on !== 'boolean') || (level !== undefined && !oneOf(level, LOG_LEVELS)) || (keep_mb !== undefined && !oneOf(keep_mb, KEEP_MB))) return undefined;
    return { type, ...(wished as { on?: boolean }) };
  },
  'auto-minimize': (input, type) => {
    const { minutes } = input;
    return only(input, 'minutes') && oneOf(minutes, MINUTES) ? { type, minutes } : undefined;
  },
  'caption-setup': (input, type) => {
    const { model } = input;
    if (model === undefined) return bare(input, type);
    return only(input, 'model') && caption(model) ? { type, model } : undefined;
  },
  'caption-remove': (input, type) => {
    const { slot } = input;
    return only(input, 'slot') && whole(slot, 0, 2) ? { type, slot } : undefined;
  },
  'caption-limit': (input, type) => {
    const { seconds } = input;
    return only(input, 'seconds') && (seconds === null || whole(seconds, 1, 300)) ? { type, seconds } : undefined;
  },
  'caption-save': (input, type) => {
    const { slot, address, model } = input;
    if (!only(input, 'slot', 'address', 'model') || !whole(slot, 0, 2)) return undefined;
    if (!text(address, 2048) || !/^https?:\/\/[^\s]+$/.test(address) || !caption(model)) return undefined;
    return { type, slot, address: address.replace(/\/+$/, ''), model };
  },
  'caption-choice': (input, type) => {
    const { mode, order } = input;
    if (!only(input, 'mode', 'order') || !oneOf(mode, ['auto', 'own', 'chosen'] as const)) return undefined;
    if (!Array.isArray(order) || order.length > 4 || !order.every((v) => whole(v, 0, 3)) || new Set(order).size !== order.length) return undefined;
    return { type, mode, order: order as number[] };
  },
  'caption-retry': (input, type) => {
    const { photos } = input;
    const some = Array.isArray(photos) && photos.length > 0 && photos.length <= 200 && photos.every((v) => whole(v, 1, Number.MAX_SAFE_INTEGER));
    return only(input, 'photos') && (photos === null || some) ? { type, photos: photos as number[] | null } : undefined;
  },
  'caption-accept': (input, type) => {
    const { address, model } = input;
    return only(input, 'address', 'model') && text(address, 2048) && text(model, 2048) ? { type, address, model } : undefined;
  },
  'caption-decline': (input, type) => {
    const { address } = input;
    return only(input, 'address') && text(address, 2048) ? { type, address } : undefined;
  },
  'caption-name': (input, type) => {
    const { address, name: called } = input;
    return only(input, 'address', 'name') && text(address, 2048) && text(called, 40) ? { type, address, name: called.trim() } : undefined;
  },
  'computer-name': (input, type) => {
    const { name: called } = input;
    return only(input, 'name') && text(called, 64) && called.trim() ? { type, name: called.trim() } : undefined;
  },
  'order-computer': (input, type) => {
    const { computer, order } = input;
    if (!only(input, 'computer', 'order') || typeof computer !== 'string' || !UUID.test(computer)) return undefined;
    return oneOf(order, ['pause', 'resume', 'update'] as const) ? { type, computer, order } : undefined;
  },
  'photo-choice': (input, type) => {
    const { choice, from } = input;
    if (from === undefined) return only(input, 'choice') && oneOf(choice, ['any_trace', 'person'] as const) ? { type, choice } : undefined;
    return only(input, 'choice', 'from') && choice === 'any_trace' && number(from, 0, 1) ? { type, choice, from } : undefined;
  },
  speed: (input, type) => {
    const { speed } = input;
    return only(input, 'speed') && oneOf(speed, ['slow', 'normal', 'fast'] as const) ? { type, speed } : undefined;
  },
  hours: (input, type) => {
    const { on, windows } = input;
    if (windows === undefined) return onOff(input, type);
    if (!only(input, 'on', 'windows') || typeof on !== 'boolean' || !Array.isArray(windows) || !windows.length || windows.length > 6) return undefined;
    const right = windows.every((each: unknown) => {
      const { from, to, ...rest } = (each ?? {}) as Input;
      return whole(from, 0, 1439) && whole(to, 1, 1440) && !Object.keys(rest).length;
    });
    return right ? { type, on, windows: windows as { from: number; to: number }[] } : undefined;
  },
  'day-limit': (input, type) => {
    const { until } = input;
    return only(input, 'until') && (until === 'end' || whole(until, 1, LATEST)) ? { type, until } : undefined;
  },
  free: (input, type) => {
    const { until } = input;
    return only(input, 'until') && (oneOf(until, ['once', 'end'] as const) || whole(until, 1, LATEST)) ? { type, until } : undefined;
  },
  'begin-now': (input, type) => (only(input) ? { type } : undefined),
  'photo-trial': (input, type) => {
    const { count } = input;
    return only(input, 'count') && whole(count, 1, 3000) ? { type, count } : undefined;
  },
  enroll: (input, type) => {
    const { code, computer } = input;
    // One that is too long is told as an address that cannot be read: see engine-backend.ts.
    return only(input, 'code', 'computer') && typeof code === 'string' && code.length > 0 && name(computer) ? { type, code, computer } : undefined;
  },
};
/** The names of all requests. */
export const KINDS = Object.keys(CHECKS) as readonly Kind[];

export function parseCommand(value: unknown): Command | undefined {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return undefined;
  const input = value as Input;
  const { type } = input;
  if (typeof type !== 'string' || !Object.hasOwn(CHECKS, type)) return undefined;
  const check = CHECKS[type as Kind] as (input: Input, type: Kind) => Command | undefined;
  return check(input, type as Kind);
}
