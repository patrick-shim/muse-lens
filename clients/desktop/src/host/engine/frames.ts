/** Reads what the engine tells. A frame that is not exactly as agreed is refused. */
import { isSituation, type Situation } from '../../../../../ui/src/words/words';
import { ClientFault, exact, integer, isPlace, object, safeText, type Result } from '../base/protocol';
import { pauseReasons, photoSteps, type PauseNews, type PhotoNews } from './types';

export function photoNews(frame: Record<string, unknown>): PhotoNews {
  exact(frame, ['v', 'type', 'post', 'slide', 'step', 'picture', 'person', 'outline', 'posted', 'sha256']);
  const { post, slide, picture, person, outline, posted, sha256 } = frame;
  const step = photoSteps.find((value) => value === frame['step']);
  if (
    typeof post !== 'string' ||
    !/^[A-Za-z0-9_-]{1,64}$/.test(post) ||
    !integer(slide) ||
    step === undefined ||
    (picture !== null &&
      (typeof picture !== 'string' || picture.length > 600_000 || !/^[A-Za-z0-9+/]+={0,2}$/.test(picture))) ||
    (person !== null && (typeof person !== 'number' || !(person >= 0 && person <= 1))) ||
    (outline !== null &&
      (!Array.isArray(outline) ||
        outline.length !== 4 ||
        !outline.every((part) => typeof part === 'number' && part >= 0 && part <= 1))) ||
    (posted !== null && (typeof posted !== 'string' || posted.length > 40 || Number.isNaN(Date.parse(posted)))) ||
    (sha256 !== null && (typeof sha256 !== 'string' || !/^[0-9a-f]{64}$/.test(sha256)))
  )
    throw new ClientFault('protocol');
  return {
    post,
    slide,
    step,
    picture,
    person,
    outline: outline as PhotoNews['outline'],
    posted,
    sha256,
  };
}
export function pauseNews(frame: Record<string, unknown>): PauseNews {
  const list = frame['list'] === true;
  exact(frame, ['v', 'type', 'reason', 'seconds', ...(list ? ['list'] : [])]);
  const reason = pauseReasons.find((value) => value === frame['reason']);
  if (reason === undefined || !integer(frame['seconds'], 86_400)) throw new ClientFault('protocol');
  return { reason, seconds: frame['seconds'], ...(list ? { list } : {}) };
}

export function connectingNews(frame: Record<string, unknown>): string {
  exact(frame, ['v', 'type', 'digits']);
  const { digits } = frame;
  if (typeof digits !== 'string' || !/^\d{6}$/.test(digits)) throw new ClientFault('protocol');
  return digits;
}

export function redact(value: string, localPaths: RegExp): string {
  return value
    .replace(/https?:\/\/\S+/gi, '[remote route]')
    .replace(/\b[0-9a-f]{64,128}\b/gi, '[digest omitted]')
    .replace(
      /iga[12]\.\S+|bearer\s+\S+|(?:cookie|token|password)\s*[=:]\s*\S+/gi,
      '[private value omitted]',
    )
    .replace(localPaths, '[local path omitted]');
}
export function failure(message: string, situation: Situation = 'engine_ended'): Result {
  return { v: 1, type: 'result', ok: false, message, situation, summary: {} };
}
export function result(frame: Record<string, unknown>, localPaths: RegExp): Result {
  const { situation, misfit, ...rest } = frame;
  exact(rest, ['v', 'type', 'ok', 'message', 'summary']);
  if (situation !== undefined && (frame['ok'] !== false || !isSituation(situation)))
    throw new ClientFault('protocol');
  if (misfit !== undefined && !isPlace(misfit)) throw new ClientFault('protocol');
  if (frame['v'] !== 1 || frame['type'] !== 'result' || typeof frame['ok'] !== 'boolean')
    throw new ClientFault('protocol');
  const summary = object(frame['summary']);
  if (
    Object.keys(summary).length > 64 ||
    Object.entries(summary).some(
      ([key, value]) => !/^[a-z][a-z_]{0,47}$/.test(key) || !integer(value),
    )
  )
    throw new ClientFault('protocol');
  return {
    v: 1,
    type: 'result',
    ok: frame['ok'],
    message: redact(safeText(frame['message'], 4096), localPaths),
    ...(situation === undefined ? {} : { situation }),
    ...(misfit === undefined ? {} : { misfit }),
    summary: summary as Record<string, number>,
  };
}
