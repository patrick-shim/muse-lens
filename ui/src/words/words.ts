// Why work waits, stops or is refused, said as what happened, what the program does and
// what the owner can do. The words of `./situations` are those of the server,
// so the screens and the command line say the same. A screen never shows a code.
import type { Limited, NextTry, PaceReason, Problem, WaitReason } from '../../../server/generated/web-v1';
import {
  CLAIM_WAITS,
  NEWS,
  NEXT_TRIES,
  PACE_WAITS,
  PROBLEMS,
  REFUSALS,
  SITUATIONS,
  SKIPS,
  UNWRITTEN,
  WAITS,
  type News,
  type Situation,
  type Words,
} from './situations';
import { atTime, count } from './format';
import { inEachLanguage } from './language';
import { say } from './say';

export type { News, PaceReason, Situation, WaitReason, Words };
export { CLAIM_WAITS };

export const isSituation = (name: unknown): name is Situation =>
  typeof name === 'string' && Object.hasOwn(SITUATIONS, name);
export const isNews = (name: unknown): name is News =>
  typeof name === 'string' && Object.hasOwn(NEWS, name);

const at = (text: string, when?: Date, now?: Date) =>
  text.replace('{when}', when ? atTime(when, now) : say('when it is time'));

/** The browser of the screens and Node both have it. */
const windows = () => globalThis.navigator?.platform?.startsWith('Win') ?? false;

/** Why work waits or stands still. `when` is the time it continues, if one is known. */
export function situation(which: Situation, when?: Date, now?: Date): Words {
  const { onWindows, ...words } = SITUATIONS[which];
  if (onWindows && windows()) words.youCan = onWindows;
  return { ...words, doing: at(words.doing, when, now) };
}

/** Why alone, for a place that says by itself when it goes on. */
export function reason(which: Situation): string {
  const { doing, youCan } = SITUATIONS[which];
  const sentences = doing.split(/(?<=\.) /).filter((sentence) => !sentence.includes('{when}'));
  return [...sentences, youCan].filter(Boolean).join(' ');
}

const UNKNOWN_WAIT = inEachLanguage(() => ({ tone: 'ok' as const, label: say('Waiting'), title: say('It waits for its turn'), doing: say('It continues {when}.', { when: '{when}' }) }));
/** The words for a waiting job, with a `label` that fits in a list. */
export function waiting(reason: WaitReason, when?: Date, now?: Date): Words & { label: string } {
  // A newer server can have a reason that this app or page does not know. It waits all the same.
  if (!Object.hasOwn(WAITS, reason)) return { ...UNKNOWN_WAIT, doing: at(UNKNOWN_WAIT.doing, when, now) };
  const shown = WAITS[reason][when ? 'timed' : 'open'];
  return { label: at(shown.label, when, now), ...situation(shown.situation, when, now) };
}

/**
 * A guess for a server that does not say which limit it is. The limits of ten minutes and of
 * an hour end sooner, so a longer wait is for the day. A short one may be the end of it.
 */
const HOURLY = 3_700_000;
export const paceLimit = (when?: Date, now = new Date()): Situation =>
  when && when.getTime() - now.getTime() > HOURLY ? 'pace_day' : PACE_WAITS.limit;

const LIMITS: Record<Limited, Situation> = { day: 'pace_day', day_lowered: 'pace_day_lowered', hours: 'hours' };

/** Why the shared pace makes a computer wait. `limit` is which one it is, if the server says so. */
export function paceWait(reason: PaceReason, when?: Date, now?: Date, limit?: Limited | null): Words {
  const why = reason !== 'limit' ? (Object.hasOwn(PACE_WAITS, reason) ? PACE_WAITS[reason] : PACE_WAITS.rest) : limit ? LIMITS[limit] : paceLimit(when, now);
  return situation(why, when, now);
}

/** One line of the history of a collection. */
export function newsLine(news: News, number = 0): { tone: Words['tone']; text: string } {
  const { tone, text } = NEWS[news];
  return { tone, text: text.replace('{count}', count(number)) };
}

const UNKNOWN_PROBLEM = inEachLanguage(() => ({ title: say('The server has a problem'), text: say('Refresh this screen to see what it is.') }));
/** What is wrong with the server or its work. */
export function serverProblem(problem: Problem): { title: string; text: string } {
  // The server may speak another language. Its words count for a problem that only a newer one knows.
  const { title, text } = Object.hasOwn(PROBLEMS, problem.kind) ? PROBLEMS[problem.kind] : (problem.said ?? UNKNOWN_PROBLEM);
  return {
    title: title.replace('{who}', problem.username ?? '').replace(' ()', '').trim(),
    text: text.replace('{count}', count(problem.count)),
  };
}

/** Words for the `code` of a refused or failed request. Unknown codes get honest words. */
export function requestProblem(code: string): Words {
  return (Object.hasOwn(REFUSALS, code) ? REFUSALS[code] : undefined) ?? REFUSALS.unknown;
}

/** Why a post was left out, by the name that the engine gives. */
export const skipped = (reason: string) => (Object.hasOwn(SKIPS, reason) ? SKIPS[reason]! : say('Could not be read'));
/** When such a post is opened again. */
export const nextTry = (next: NextTry) => NEXT_TRIES[next];

/** Why no caption came of a photo, by the name that the app gives. */
export const unwritten = (reason: string) => (Object.hasOwn(UNWRITTEN, reason) ? UNWRITTEN[reason]! : reason.startsWith('format') ? UNWRITTEN.format : UNWRITTEN.unknown);

/** Which photos are saved. */
export const PHOTO_CHOICES = inEachLanguage(
  () =>
    [
      { value: 'any_trace', label: say('Any trace of a person') },
      { value: 'person', label: say('Photos with a person') },
    ] as const,
);
