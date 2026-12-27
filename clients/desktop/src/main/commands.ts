// The one place where a request of the screen is checked before it reaches a backend.
import type { Command, ProfileRequest } from '../shared/view';

const oneOf = <T extends string>(value: unknown, allowed: readonly T[]): value is T =>
  (allowed as readonly unknown[]).includes(value);
const number = (value: unknown, min: number, max: number): value is number =>
  typeof value === 'number' && Number.isFinite(value) && value >= min && value <= max;
const name = (value: unknown): value is string =>
  typeof value === 'string' && value.length > 0 && value.length <= 64;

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

export function parseCommand(value: unknown): Command | undefined {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return undefined;
  const input = value as Record<string, unknown>;
  const keys = (...expected: string[]) =>
    Object.keys(input).sort().join() === ['type', ...expected].sort().join();
  const type = input['type'];
  if (oneOf(type, ['pause', 'stop', 'resume', 'collect', 'cancel-wait', 'gallery', 'dismiss'] as const))
    return keys() ? { type } : undefined;
  if (type === 'theme' && keys('theme') && oneOf(input['theme'], ['system', 'light', 'dark'] as const))
    return { type, theme: input['theme'] };
  if (oneOf(type, ['all-profiles', 'retry', 'check-connection', 'update-now'] as const))
    return keys() ? { type } : undefined;
  // `confirmed` is never taken from a request: see control.ts.
  if (type === 'switch-account' && keys()) return { type };
  const slot = input['slot'];
  const whole = (v: unknown, min: number, max: number): v is number => Number.isInteger(v) && number(v, min, max);
  if (oneOf(type, ['caption-check', 'caption-refresh'] as const)) return keys() ? { type } : undefined;
  if (type === 'caption-remove' && keys('slot') && whole(slot, 0, 2)) return { type, slot };
  if (type === 'caption-limit' && keys('seconds') && (input['seconds'] === null || whole(input['seconds'], 1, 300)))
    return { type, seconds: input['seconds'] as number | null };
  if (type === 'caption-save' && keys('slot', 'address', 'model') && whole(slot, 0, 2)) {
    const { address, model } = input;
    if (typeof address !== 'string' || address.length > 2048 || !/^https?:\/\/[^\s]+$/.test(address)) return undefined;
    if (typeof model !== 'string' || !/^[^\s]{1,128}$/.test(model)) return undefined;
    return { type, slot, address: address.replace(/\/+$/, ''), model };
  }
  const order = input['order'];
  if (type === 'caption-choice' && keys('mode', 'order') && oneOf(input['mode'], ['auto', 'own', 'chosen'] as const) &&
    Array.isArray(order) && order.length <= 4 && order.every((v) => whole(v, 0, 3)) && new Set(order).size === order.length)
    return { type, mode: input['mode'], order: order as number[] };
  const photos = input['photos'];
  if (type === 'caption-retry' && keys('photos') &&
    (photos === null || (Array.isArray(photos) && photos.length > 0 && photos.length <= 200 && photos.every((v) => whole(v, 1, Number.MAX_SAFE_INTEGER)))))
    return { type, photos: photos as number[] | null };
  if (type === 'caption-name' && keys('address', 'name') && typeof input['address'] === 'string' && input['address'].length <= 2048 &&
    typeof input['name'] === 'string' && input['name'].length <= 40)
    return { type, address: input['address'], name: input['name'].trim() };
  if (type === 'photo-choice' && keys('choice', 'from') && input['choice'] === 'any_trace' && number(input['from'], 0, 1))
    return { type, choice: 'any_trace', from: input['from'] };
  if (type === 'speed' && keys('speed') && oneOf(input['speed'], ['slow', 'normal', 'fast'] as const)) return { type, speed: input['speed'] };
  if (type === 'photo-trial' && keys('count') && whole(input['count'], 1, 3000)) return { type, count: input['count'] };
  if (type === 'photo-trial-stop' && keys()) return { type };
  if (type === 'photo-choice' && keys('choice') && oneOf(input['choice'], ['any_trace', 'person'] as const))
    return { type, choice: input['choice'] };
  if (oneOf(type, ['auto-resume', 'notify', 'ticker'] as const) && keys('on') && typeof input['on'] === 'boolean') return { type, on: input['on'] };
  if (type === 'select-profile' && keys('name') && name(input['name'])) return { type, name: input['name'] };
  if (type === 'enroll' && keys('code', 'computer') && typeof input['code'] === 'string' &&
    input['code'].length > 0 && input['code'].length <= 512 && name(input['computer']))
    return { type, code: input['code'], computer: input['computer'] };
  return undefined;
}
