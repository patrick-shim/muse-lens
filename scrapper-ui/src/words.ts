// Why work waits, stops or is refused, said as what happened, what the program does and
// what the owner can do. The words are in `scrapper-server/crates/core/src/situations.rs`,
// so the screens and the command line say the same. A screen never shows a code.
import type { PaceReason, WaitReason } from '../../scrapper-server/generated/web-v1';
import {
  PACE_WAITS,
  REFUSALS,
  SITUATIONS,
  WAITS,
  type Situation,
  type Words,
} from '../../scrapper-server/generated/situations';
import { until } from './format';

export type { PaceReason, Situation, WaitReason, Words };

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

/** Why the shared pace makes a computer wait. */
export function paceWait(reason: PaceReason, when?: Date, now?: Date): Words {
  return situation(PACE_WAITS[reason], when, now);
}

/** Words for the `code` of a refused or failed request. Unknown codes get honest words. */
export function requestProblem(code: string): Words {
  return (Object.hasOwn(REFUSALS, code) ? REFUSALS[code] : undefined) ?? REFUSALS.unknown;
}
