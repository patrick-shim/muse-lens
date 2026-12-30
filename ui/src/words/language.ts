// The language of what a person reads. English stands in the code; a catalog has the Korean for
// each phrase, so another language is one more file. `server/crates/language` does the same for
// the server and the commands. Codes, names and logs are never translated.
//
// `{name}` in a phrase stands for a value. `one|many` has a form for exactly one and another for
// every other `{count}`; a language without the difference gives one form.
import { APP_SETTINGS } from '../../../server/generated/app-settings';

export const LANGUAGES = APP_SETTINGS.language.values;
export type Language = (typeof LANGUAGES)[number];
/** What a language is called by those who speak it. */
export const nameOf = (one: Language) => new Intl.DisplayNames([one], { type: 'language' }).of(one) ?? one;

/** What a program was started with, as for the commands. A page has no such thing. */
const asked = (globalThis as { process?: { env?: Record<string, string | undefined> } }).process?.env?.['MUSELENS_LANGUAGE'];
/** Without a choice. */
export const FIRST: Language = LANGUAGES.find((one) => one === asked) ?? APP_SETTINGS.language.default;
/** What everything spoke before there was a choice. Whoever used it then keeps it. */
export const BEFORE: Language = 'ko';
let language: Language = FIRST;
/** The language of this program from now on. What is shown already has to be drawn again. */
export const speak = (chosen: Language) => void (language = chosen);
export const spoken = () => language;

type Names<P> = P extends `${string}{${infer Name}}${infer Rest}` ? Name | Names<Rest> : never;
type Values<P> = [Names<P>] extends [never] ? [] : [values: Readonly<Record<Names<P>, string | number>>];
type Catalog = Readonly<Record<string, string>>;

function filled(words: string, values: Readonly<Record<string, string | number>> = {}) {
  // Without a count, a `|` is only itself.
  const [one, many] = 'count' in values ? words.split('|') : [words];
  const form = many !== undefined && String(values.count) !== '1' ? many : one!;
  return form.replace(/\{(\w+)\}/g, (hole, name: string) => (Object.hasOwn(values, name) ? String(values[name]) : hole));
}

/** For the clocks and dates that the browser writes. */
export const locale = () => (language === 'ko' ? 'ko-KR' : 'en-US');

/** Says the phrases of one catalog. One that is missing there, or that has other values, does not compile. */
export const phrases =
  <C extends Catalog>(korean: C) =>
  <P extends keyof C & string>(english: P, ...[values]: Values<P>): string =>
    filled(language === 'ko' ? korean[english]! : english, values);

/** The same for words that are only known while the program runs. An unknown one stays as it is. */
export const translated = (korean: Catalog, english: string): string => (language === 'ko' && Object.hasOwn(korean, english) ? korean[english]! : english);

/** A table with words in it, which are always those of the present language. It has to be the same in each but for the words. */
export function inEachLanguage<T extends object>(table: () => T): T {
  const made: Partial<Record<Language, T>> = {};
  const now = () => (made[language] ??= table());
  return new Proxy(now(), { get: (_, name) => Reflect.get(now(), name) as unknown });
}

/** What is new in a version is written in both languages where that is decided, and not in a catalog. */
export const notesOf = ({ notes, notes_en }: { notes: readonly string[]; notes_en?: readonly string[] | undefined }) => (language !== 'ko' && notes_en?.length ? notes_en : notes);
