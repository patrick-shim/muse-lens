// How far each collection is, kept over pauses and restarts: its working time, how many
// photos went where, and which of its photos still wait for a caption.
import { isFields, readSmall, writeSmall, type Fields, type Unreadable } from '../base/small-file';
import type { PhotoChoice } from '../../../../../server/generated/web-v1';
import type { Outline, PhotoStep, PhotosView } from '../../shared/view';

export type Counts = PhotosView['counts'];
/** A saved photo that waits for its caption. */
export type Saved = { sha256: string; id: string; slide: number; /** When it was on the NAS. */ saved?: number; posted?: number; person?: number; outline?: Outline };
export type Collection = {
  /** When it was last touched. */
  at: number;
  /** Working time in milliseconds. */
  elapsed: number;
  counts: Counts;
  /** Time and posts from which the speed is known. */
  pace: { ms: number; posts: number };
  /** How far the last photos were, so one that is taken up again is not counted twice. */
  steps: Record<string, PhotoStep>;
  waiting: Saved[];
  /** Which photos it saves. The server fixes that when the work on a profile begins. */
  choice?: PhotoChoice | undefined;
  /** The last ones that are through with it, newest first. */
  finished?: Finished[] | undefined;
  /** The posts of `profile` as they were counted last. A run that goes on reads the list from its top again. */
  reached?: Reached | undefined;
};
export type Finished = Saved & { text?: string; slot?: number; ms?: number };
export type Reached = { profile: string; done: number; found: number; total: number };
type Kept = {
  collections: Record<string, Collection>;
  /** What this computer last saved of each profile. `of` is the collection. */
  profiles: Record<string, { of: string; at: number; saved: number }>;
};

const MOST = 50;
/** Written at most this often while photos come in. */
const REST = 3_000;

export const noCounts = (): Counts => ({ downloaded: 0, compared: 0, checked: 0, saved: 0, kept: 0, noPerson: 0, captioned: 0 });
export const freshCollection = (): Collection => ({
  at: 0,
  elapsed: 0,
  counts: noCounts(),
  pace: { ms: 0, posts: 0 },
  steps: {},
  waiting: [],
});

/** A number that can be counted on: `JSON.parse` also gives what an earlier or a broken app wrote. */
const amount = (value: unknown) => (typeof value === 'number' && value >= 0 && value < Number.MAX_SAFE_INTEGER ? value : 0);
/** The same with each number it has to have. */
const amounts = <T extends Record<string, number>>(fresh: T, known: unknown) =>
  Object.fromEntries(Object.keys(fresh).map((name) => [name, amount(isFields(known) ? known[name] : 0)])) as T;
/** Those that are what they should be. One bad entry costs only itself. */
const whole = <T>(known: unknown, of: (value: Fields) => T | undefined): Record<string, T> =>
  Object.fromEntries(
    Object.entries(isFields(known) ? known : {}).flatMap(([name, value]) => {
      const entry = isFields(value) ? of(value) : undefined;
      return entry ? [[name, entry]] : [];
    }),
  );
const photosOf = <T extends Saved>(known: unknown) =>
  (Array.isArray(known) ? known : []).filter(
    (photo): photo is T => isFields(photo) && typeof photo.sha256 === 'string' && typeof photo.id === 'string' && typeof photo.slide === 'number',
  );

/** Written by an earlier version, one may know less. */
function collectionOf(known: Fields): Collection {
  const { at, elapsed, pace, steps, waiting, choice, finished, reached } = known;
  const fresh = freshCollection();
  const counts = amounts(fresh.counts, known.counts);
  // Up to 0.00.13 every photo counted as compared, before anyone looked for a person.
  counts.checked = Math.max(counts.checked, counts.kept + counts.saved + counts.noPerson);
  counts.compared = Math.min(counts.compared, counts.checked - counts.noPerson);
  // With every field named, a new one cannot be forgotten here.
  const all: { [Field in keyof Required<Collection>]: Collection[Field] } = {
    at: amount(at),
    elapsed: amount(elapsed),
    counts,
    pace: amounts(fresh.pace, pace),
    steps: isFields(steps) ? (steps as Collection['steps']) : {},
    waiting: photosOf(waiting),
    choice: typeof choice === 'string' ? (choice as PhotoChoice) : undefined,
    finished: Array.isArray(finished) ? photosOf<Finished>(finished) : undefined,
    reached: isFields(reached) && typeof reached.profile === 'string' ? { profile: reached.profile, ...amounts({ done: 0, found: 0, total: 0 }, reached) } : undefined,
  };
  return all;
}
const lastOf = ({ of, at, saved }: Fields) => (typeof of === 'string' ? { of, at: amount(at), saved: amount(saved) } : undefined);

export class Collections {
  readonly #kept: Kept;
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    readonly path?: string,
    unreadable?: Unreadable,
  ) {
    const { collections, profiles } = path ? readSmall(path, unreadable) : {};
    this.#kept = { collections: whole(collections, collectionOf), profiles: whole(profiles, lastOf) };
  }

  /** The collection with this name, a new one if there is none. */
  of(name: string): Collection {
    return (this.#kept.collections[name] ??= freshCollection());
  }

  /** The collection with this name, if there is one. */
  known(name: string): Collection | undefined {
    return this.#kept.collections[name];
  }

  /** The server has given a collection its real name. */
  rename(from: string, to: string) {
    const collection = this.#kept.collections[from];
    if (!collection || from === to) return;
    delete this.#kept.collections[from];
    const known = this.#kept.collections[to];
    if (known) {
      collection.elapsed += known.elapsed;
      collection.pace.ms += known.pace.ms;
      collection.pace.posts += known.pace.posts;
      for (const count of Object.keys(known.counts) as (keyof Counts)[]) collection.counts[count] += known.counts[count];
      if (known.reached && (collection.reached?.done ?? 0) < known.reached.done) collection.reached = known.reached;
      collection.steps = { ...known.steps, ...collection.steps };
      collection.waiting = [...known.waiting, ...collection.waiting];
      collection.finished = [...(collection.finished ?? []), ...(known.finished ?? [])];
    }
    this.#kept.collections[to] = collection;
    for (const last of Object.values(this.#kept.profiles)) if (last.of === from) last.of = to;
  }

  saved(profile: string, collection: string, now = Date.now()) {
    const last = this.#kept.profiles[profile];
    this.#kept.profiles[profile] = { of: collection, at: now, saved: last?.of === collection ? last.saved + 1 : 1 };
  }
  last(profile: string) {
    const last = this.#kept.profiles[profile];
    return last && { at: last.at, saved: last.saved };
  }

  /** Something changed. It is written soon, or at once when the work stops. */
  touched(name: string, atOnce = false) {
    const collection = this.#kept.collections[name];
    if (collection) collection.at = Date.now();
    if (atOnce) return this.write();
    this.#timer ??= setTimeout(() => this.write(), REST);
    this.#timer.unref?.();
  }
  write() {
    clearTimeout(this.#timer);
    this.#timer = undefined;
    const names = Object.entries(this.#kept.collections).sort((a, b) => b[1].at - a[1].at);
    for (const [name] of names.slice(MOST)) delete this.#kept.collections[name];
    if (this.path) writeSmall(this.path, this.#kept);
  }
}
