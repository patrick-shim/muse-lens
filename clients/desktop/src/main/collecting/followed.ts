// Which collection runs, how far it is, and how long was worked on it. One that goes on after a
// pause or a rest keeps its numbers, also when the app was closed meanwhile.
import { isActive } from '../../host/base/run-presentation';
import type { HostState } from '../../host/base/types';
import type { Collection, Collections } from '../photos/collections';
import { reachedNow } from './engine-view';
import type { PhotoFeed } from '../photos/photos';

export class Followed {
  readonly #collections: Collections;
  readonly #photos: PhotoFeed;
  /** Its name on the server, or one of its own before the server gave it one. */
  name = '';
  #started: string | null = null;
  /** Whose collection runs or ran last, or nobody's when it was all profiles. */
  #of: string | null = null;
  /** Since when its time is counted. */
  counting: number | undefined;
  /** Whether the page of this run was opened yet. */
  #page: 'before' | 'loading' | 'open' = 'before';

  constructor(collections: Collections, photos: PhotoFeed) {
    this.#collections = collections;
    this.#photos = photos;
  }

  get now(): Collection | undefined {
    return this.name ? this.#collections.of(this.name) : undefined;
  }
  /** So many photos the collection has saved in all its runs. The engine counts each run from nothing. */
  saved(run: HostState['run'] | undefined): number {
    return Math.max(this.now?.counts.saved ?? 0, run?.progress?.saved ?? 0);
  }
  get pageOpen() {
    return this.#page === 'open';
  }
  touched() {
    this.#collections.touched(this.name);
  }

  /** `ran` is whether a run was going on at the last look. */
  follow({ run, recovery, browser, mode, selectedProfile, processing }: HostState, ran: boolean) {
    const running = isActive(run);
    if (running) this.#of = mode === 'one' ? selectedProfile : null;
    const name = recovery.current?.campaign_id;
    const begins = run.startedAt !== this.#started;
    this.#started = run.startedAt;
    if (begins) this.#page = 'before';
    if (this.#page === 'before' && running && browser.loading) this.#page = 'loading';
    else if (this.#page === 'loading' && !browser.loading) this.#page = 'open';
    if (begins && run.startedAt) {
      this.count(false);
      this.#show(name ?? `new:${run.startedAt}`);
    } else if (name && name !== this.name) {
      // The host often learns the name only after the run has paused.
      const same = !!recovery.current && [null, this.#of].includes(recovery.current.profile_username);
      if (this.name.startsWith('new:') && (running || ran || (same && run.phase !== 'completed'))) {
        this.#collections.rename(this.name, name);
        this.name = name;
      } else this.#show(name);
    } else if (!name && !run.progress && !running && this.name) this.#show('');
    // Before the engine has the work it tells no values at all, which is not the choice of sure photos only.
    if (running && processing && processing.confidence_threshold !== null && this.now) {
      const choice = processing.uncertain_threshold === null ? 'person' : 'any_trace';
      if (this.now.choice !== choice) {
        this.now.choice = choice;
        this.touched();
      }
    }
    if (running && run.progress && this.now) {
      const reached = reachedNow(run.progress, this.now.reached);
      this.now.reached = reached;
      // The speed counts only the posts beyond the ones that were done before. How many these are
      // is known with the list.
      if (run.progress.scope_total !== null) this.#photos.posts(Math.max(0, reached.done - run.progress.history_terminal));
      this.touched();
    }
    if (running !== (this.counting !== undefined)) this.count(running);
  }

  #show(name: string) {
    this.name = name;
    this.#photos.begin(this.now);
  }

  /** The working time goes into the collection, so a crash loses little of it. */
  count(on = this.counting !== undefined) {
    const now = Date.now();
    if (this.counting !== undefined && this.now) {
      this.now.elapsed += now - this.counting;
      if (!on) this.#photos.end(now);
      this.#collections.touched(this.name, !on);
    }
    this.counting = on ? now : undefined;
  }
}
