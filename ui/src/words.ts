// Why work waits, stops or is refused, said as what happened, what the program does and
// what the owner can do. The words are in `server/crates/core/src/situations.rs`,
// so the screens and the command line say the same. A screen never shows a code.
import type { PaceReason, Problem, WaitReason } from '../../server/generated/web-v1';
import {
  CLAIM_WAITS,
  NEWS,
  PACE_WAITS,
  PROBLEMS,
  REFUSALS,
  SITUATIONS,
  WAITS,
  type News,
  type Situation,
  type Words,
} from '../../server/generated/situations';
import { count, until } from './format';

export type { News, PaceReason, Situation, WaitReason, Words };
export { CLAIM_WAITS };

export const isSituation = (name: unknown): name is Situation =>
  typeof name === 'string' && Object.hasOwn(SITUATIONS, name);
export const isNews = (name: unknown): name is News =>
  typeof name === 'string' && Object.hasOwn(NEWS, name);

const at = (text: string, when?: Date, now?: Date) =>
  text.replace('{when}', when ? `${until(when, now)}에` : '때가 되면');

/** Why work waits or stands still. `when` is the time it continues, if one is known. */
export function situation(which: Situation, when?: Date, now?: Date): Words {
  const words = SITUATIONS[which];
  return { ...words, doing: at(words.doing, when, now) };
}

/** The words for a waiting job, with a `label` that fits in a list. */
export function waiting(reason: WaitReason, when?: Date, now?: Date): Words & { label: string } {
  const shown = WAITS[reason][when ? 'timed' : 'open'];
  return { label: at(shown.label, when, now), ...situation(shown.situation, when, now) };
}

/** The limits of ten minutes and of an hour end sooner, so a longer wait is for the day. */
const HOURLY = 3_700_000;
export const paceLimit = (when?: Date, now = new Date()): Situation =>
  when && when.getTime() - now.getTime() > HOURLY ? 'pace_day' : PACE_WAITS.limit;

/** Why the shared pace makes a computer wait. */
export function paceWait(reason: PaceReason, when?: Date, now?: Date): Words {
  return situation(reason === 'limit' ? paceLimit(when, now) : PACE_WAITS[reason], when, now);
}

/** One line of the history of a collection. */
export function newsLine(news: News, number = 0): { tone: Words['tone']; text: string } {
  const { tone, text } = NEWS[news];
  return { tone, text: text.replace('{count}', count(number)) };
}

/** What is wrong with the server or its work. */
export function serverProblem(problem: Problem): { title: string; text: string } {
  const { title, text } = PROBLEMS[problem.kind];
  return {
    title: title.replace('{who}', problem.username ?? '').trim(),
    text: text.replace('{count}', count(problem.count)),
  };
}

/** Words for the `code` of a refused or failed request. Unknown codes get honest words. */
export function requestProblem(code: string): Words {
  return (Object.hasOwn(REFUSALS, code) ? REFUSALS[code] : undefined) ?? REFUSALS.unknown;
}
