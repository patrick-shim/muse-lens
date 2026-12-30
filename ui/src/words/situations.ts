// The words of `server/crates/core/src/base/situations.rs` in the present language. Take them from
// here and never from the generated file, which has only the English ones.
import * as english from '../../../server/generated/situations';
import korean from '../../../server/crates/language/ko/core.json';
import { inEachLanguage, translated } from './language';

const spoken = <T>(value: T): T => {
  if (typeof value === 'string') return translated(korean, value) as T;
  if (typeof value !== 'object' || value === null) return value;
  return Object.fromEntries(Object.entries(value).map(([name, inner]) => [name, spoken(inner)])) as T;
};
const words = <T extends object>(table: T) => inEachLanguage(() => spoken(table));

export const SITUATIONS = words(english.SITUATIONS);
export const REFUSALS = words(english.REFUSALS);
export const STARTS = words(english.STARTS);
export const TRIALS = words(english.TRIALS);
export const UNREAD = words(english.UNREAD);
export const WAITS = words(english.WAITS);
export const NEWS: Readonly<Record<News, { tone: Words['tone']; text: string }>> = words(english.NEWS);
export const PROBLEMS = words(english.PROBLEMS);
export const SKIPS = words(english.SKIPS);
export const UNWRITTEN = words(english.UNWRITTEN);
export const NEXT_TRIES = words(english.NEXT_TRIES);
export const PARTS = words(english.PARTS);

export { CLAIM_WAITS, MOST_CHOSEN, MOST_SETS, PACE_WAITS, TOLD_AFTER } from '../../../server/generated/situations';
export type { News, Situation, Words } from '../../../server/generated/situations';
type News = english.News;
type Words = english.Words;
