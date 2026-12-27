// How far each collection is, kept over pauses and restarts: its working time, how many
// photos went where, and which of its photos still wait for a caption.
import { readFile, writeFile } from './own';
import type { PhotoChoice } from '../../../../server/generated/web-v1';
import type { Outline, PhotoStep, PhotosView } from '../shared/view';

export type Counts = PhotosView['counts'];
/** A saved photo that waits for its caption. */
export type Saved = { sha256: string; id: string; slide: number; posted?: number; person?: number; outline?: Outline };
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
  choice?: PhotoChoice;
};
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

export class Collections {
  readonly #kept: Kept;
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(readonly path?: string) {
    const { collections, profiles } = path ? readFile<Kept>(path) : {};
    // Written by an earlier version, one may know less.
    const whole = Object.entries(collections ?? {}).map(([name, known]) => {
      const fresh = freshCollection();
      const counts = { ...fresh.counts, ...known.counts };
      // Up to 0.00.13 every photo counted as compared, before anyone looked for a person.
      counts.checked = Math.max(counts.checked, counts.kept + counts.saved + counts.noPerson);
      counts.compared = Math.min(counts.compared, counts.checked - counts.noPerson);
      return [name, { ...fresh, ...known, counts }];
    });
    this.#kept = { collections: Object.fromEntries(whole) as Kept['collections'], profiles: { ...profiles } };
  }

  /** The collection with this name, a new one if there is none. */
  of(name: string): Collection {
    return (this.#kept.collections[name] ??= freshCollection());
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
      collection.steps = { ...known.steps, ...collection.steps };
      collection.waiting = [...known.waiting, ...collection.waiting];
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
    if (this.path) writeFile(this.path, this.#kept);
  }
}
