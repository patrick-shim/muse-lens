// What the engine tells about each photo while it works, kept for the screen: the photos on
// their way, the one looked at now, and how many of this run went where. Pure.
import { ticks } from '../../host/base/ticks';
import { LONGEST_CAPTION } from '../../host/captions/program';
import type { CaptionReport } from '../../host/base/types';
import { freshCollection, type Collection, type Finished, type Saved } from './collections';
import { KEPT } from './pictures';
import type { FinishedPhoto, Outline, Pause, PhotosView, PhotoStage, PhotoStep, Step } from '../../shared/view';

/** `picture` is the address of a small picture (`Pictures`). */
export type PhotoNews = {
  id: string;
  slide: number;
  step: PhotoStep;
  picture?: string;
  person?: number;
  outline?: Outline;
  posted?: number;
  sha256?: string;
};
type Written = Saved & { text: string; slot: number; at: number; ms?: number };
export type PauseNews = { reason: 'step' | 'limit' | 'turn' | 'rest' | 'slow_down'; seconds: number; list?: true };

const STAGE: Record<PhotoStep, PhotoStage> = {
  downloading: 'download',
  comparing: 'compare',
  kept: 'compare',
  person: 'person',
  no_person: 'person',
  sending: 'nas',
  sent: 'nas',
};
const STEP: Partial<Record<PhotoStep, Step>> = {
  downloading: 'download',
  comparing: 'compare',
  person: 'person',
  sending: 'send',
};
/** How many stages a photo has behind it. Only one that is to be saved is looked for on the NAS. */
const PASSED: Record<PhotoStep, number> = {
  downloading: 0,
  person: 1,
  no_person: 2,
  comparing: 2,
  kept: 3,
  sending: 3,
  sent: 4,
};
const PASSING = ['downloaded', 'checked', 'compared', 'saved'] as const;
const SITUATION = { limit: 'pace', turn: 'pace', rest: 'rest', slow_down: 'too_many_requests' } as const;
const SHOWN = 12;
const ENOUGH = 5;
const LATEST = KEPT;
/** Photos remembered by their step, so one that is taken up again counts once. */
const REMEMBERED = 40;
/** The captions of a collection that are still shown with it. */
const SHOWN_WRITTEN = 4;
/** Finished photos that are shown, and of those that wait for a caption at least the newest ones. */
const FINISHED = 10;
const SHOWN_WAITING = 2;
/** Saved photos whose caption is waited for. */
const WAITING = 3_000;

export class PhotoFeed {
  #flow: PhotoNews[] = [];
  #collection: Collection = freshCollection();
  #written: Written[] = [];
  #writing: Written | undefined;
  /** When a photo of the collection was heard of last, to show what is newer. */
  #seen = 0;
  /** Whether anything tells about captions here. */
  #captions = false;
  /** Photos that no computer can write a caption for. */
  #lost = new Set<string | null>();
  #latest: string[] = [];
  #pause: Pause | undefined;
  #next: number | undefined;
  #heard: number | undefined;
  /** Posts done by this run since `at`, to tell how long the others take. */
  #pace: { at: number; last: number; posts: number } | undefined;

  /** Another run. The same collection goes on with its numbers, a new one begins at zero. */
  begin(collection: Collection = freshCollection()) {
    this.end();
    if (collection !== this.#collection) {
      this.#flow = [];
      this.#written = [];
      this.#writing = undefined;
    }
    this.#collection = collection;
    this.#pause = undefined;
    this.#next = undefined;
    this.#heard = undefined;
  }

  /** The run is over. Its speed stays known for the next one. */
  end(now = Date.now()) {
    if (this.#pace) {
      this.#collection.pace.ms += now - this.#pace.at;
      this.#collection.pace.posts += this.#pace.posts;
    }
    this.#pace = undefined;
  }

  /** How many posts of the profile are done. A run over all profiles begins again at zero. */
  posts(done: number, now = Date.now()) {
    this.#pace ??= { at: now, last: done, posts: 0 };
    this.#pace.posts += Math.max(0, done - this.#pace.last);
    this.#pace.last = done;
  }

  /** The selected profile changed, and with it whose photos are shown. */
  show(latest: readonly string[]) {
    this.#latest = latest.slice(0, LATEST);
  }

  /** Where the picture of a photo is found from now on. */
  moved(from: string, to: string) {
    this.#latest = this.#latest.map((address) => (address === from ? to : address));
  }

  /** The address of its picture is given back, when it has one. */
  photo(news: PhotoNews, now = Date.now()): string | undefined {
    this.#heard = now;
    this.#pause = undefined;
    const before = this.#flow.find((photo) => photo.id === news.id);
    const earlier = this.#collection.steps[news.id];
    const photo = { ...before, ...news };
    // One photo is handled at a time. One that went no further was given up with its post.
    this.#flow = [photo, ...this.#flow.filter((p) => p.id !== news.id && STEP[p.step] === undefined)].slice(0, SHOWN);
    // Its caption stays in view while the next photo is only being fetched.
    if (photo.picture) this.#seen = now;
    if (before?.step === news.step) return photo.picture;
    const { counts, steps } = this.#collection;
    const known = earlier && PASSED[earlier] >= PASSED[news.step] ? earlier : news.step;
    delete steps[news.id];
    steps[news.id] = known;
    for (const old of Object.keys(steps).slice(0, -REMEMBERED)) delete steps[old];
    const passed = earlier ? PASSED[earlier] : 0;
    if (passed >= PASSED[news.step] && earlier) return photo.picture;
    for (const stage of PASSING.slice(passed, PASSED[news.step])) counts[stage]++;
    if (news.step === 'kept') counts.kept++;
    if (news.step === 'no_person') counts.noPerson++;
    if (news.step === 'sent' && news.sha256) {
      const { id, slide, posted, person, outline } = photo;
      if (this.#collection.waiting.length >= WAITING) this.#collection.waiting.shift();
      this.#collection.waiting.push({
        sha256: news.sha256,
        id,
        slide,
        saved: now,
        ...(posted === undefined ? {} : { posted }),
        ...(person === undefined ? {} : { person }),
        ...(outline ? { outline } : {}),
      });
    }
    if (news.step === 'sent' && photo.picture) this.#latest = [photo.picture, ...this.#latest].slice(0, LATEST);
    return photo.picture;
  }

  /** The server says that no photo waits for a caption, so none of these does. */
  settled(): boolean {
    const { waiting, counts } = this.#collection;
    counts.captioned += waiting.length;
    this.#finish(waiting.slice(-FINISHED).reverse());
    this.#collection.waiting = [];
    return waiting.length > 0;
  }

  /** What the caption program tells. Says whether the numbers of the collection changed. */
  captions(report: CaptionReport | undefined, now = Date.now()): boolean {
    this.#captions = report !== undefined;
    const { waiting, counts } = this.#collection;
    const at = new Map(waiting.map((saved) => [saved.sha256, saved]));
    let changed = false;
    // Nobody is in it, so it gets none.
    for (const entry of report?.done ?? []) if (entry.reason === 'no_human' && at.delete(entry.sha256)) changed = true;
    this.#lost = new Set((report?.given_up ?? []).map((photo) => photo.sha256));
    for (const entry of [...(report?.done ?? [])].reverse()) {
      const saved = entry.reason === '' && at.get(entry.sha256);
      if (!saved) continue;
      at.delete(entry.sha256);
      counts.captioned++;
      this.#finish([{ ...saved, text: entry.text, slot: entry.slot, ms: entry.ms }]);
      changed = true;
      this.#written = [{ ...saved, text: entry.text, slot: entry.slot, at: entry.at, ms: entry.ms }, ...this.#written].slice(0, SHOWN_WRITTEN);
    }
    if (changed) this.#collection.waiting = [...at.values()];
    const { now: writing } = report ?? {};
    const saved = writing && now - writing.since < LONGEST_CAPTION ? at.get(writing.sha256) : undefined;
    this.#writing = saved && writing && { ...saved, text: writing.text, slot: writing.slot, at: writing.since };
    return changed;
  }

  #finish(photos: Finished[]) {
    this.#collection.finished = [...photos, ...(this.#collection.finished ?? [])].slice(0, FINISHED);
  }

  /** Photos on the NAS: a few that wait, the one whose caption is written, and before all others those that are through. */
  #finished(picture: (sha256: string) => string | undefined, computer: (slot: number) => { name: string }): FinishedPhoto[] {
    const { waiting, finished = [] } = this.#collection;
    const writing = this.#writing;
    // The newest is the last. Without anything that writes captions they are all through.
    const wait = waiting.filter(({ sha256 }) => sha256 !== writing?.sha256 && !this.#lost.has(sha256)).slice(-FINISHED).reverse();
    const few = Math.max(SHOWN_WAITING, FINISHED - finished.length - (writing ? 1 : 0));
    const shown = (photo: Finished, state: FinishedPhoto['state']): FinishedPhoto[] => {
      const src = picture(photo.sha256);
      if (!src) return [];
      const { id, slide, saved, posted, person, text, slot, ms } = photo;
      const name = slot === undefined ? '' : computer(slot).name;
      return [{
        id, src, slide, state,
        ...(saved === undefined ? {} : { savedAt: saved }),
        ...(posted === undefined ? {} : { posted }),
        ...(person === undefined ? {} : { person }),
        ...(text ? { text } : {}),
        ...(name ? { computer: name } : {}),
        ...(ms === undefined ? {} : { seconds: ms / 1000 }),
      }];
    };
    return [
      ...wait.slice(0, few).flatMap((photo) => shown(photo, this.#captions ? 'waiting' : 'done')),
      ...(writing ? shown(writing, 'writing') : []),
      ...finished.flatMap((photo) => shown(photo, 'done')),
    ].slice(0, FINISHED);
  }

  /** Saved photos of this collection that still get a caption. */
  get waiting() {
    return this.#collection.waiting.filter((saved) => !this.#lost.has(saved.sha256)).length;
  }

  pause(news: PauseNews, now = ticks.now()) {
    this.#heard = ticks.shown(now);
    const until = now + news.seconds * 1000;
    if (news.reason === 'step') this.#next = until;
    else this.#pause = { situation: SITUATION[news.reason], from: now, until, ...(news.list ? { list: true } : {}), ...(news.reason === 'turn' ? { turn: true } : {}) };
  }

  view(
    now = Date.now(),
    /** The kept picture of a saved photo, and what the caption computers are. */
    picture: (sha256: string) => string | undefined = () => undefined,
    computer: (slot: number) => { name: string; seconds?: number } = () => ({ name: '' }),
  ): { photos: PhotosView; step?: Step; pause?: Pause; next?: number; heard?: number; perPost?: number } {
    const [first] = this.#flow;
    const collection = this.#collection;
    const written = this.#writing ?? (this.#written[0] && this.#written[0].at >= this.#seen ? this.#written[0] : undefined);
    const ended = this.#writing ? [this.#writing, ...this.#written] : this.#written;
    const captioned = new Set(ended.map((photo) => photo.id));
    // Its caption was written before the last few. It must not go back to those that wait for one.
    const waits = new Set(collection.waiting.map((photo) => photo.sha256));
    const through = (sha256: string) => this.#captions && !waits.has(sha256);
    const posts = collection.pace.posts + (this.#pace?.posts ?? 0);
    const took = collection.pace.ms + (this.#pace ? now - this.#pace.at : 0);
    const shown = (photo: Written) => {
      const src = picture(photo.sha256) ?? this.#flow.find((p) => p.id === photo.id)?.picture;
      return { id: photo.id, ...(src ? { src } : {}) };
    };
    const about = ({ slide, person, outline, posted }: Saved | PhotoNews) => ({
      slide,
      ...(person === undefined ? {} : { person }),
      ...(outline ? { outline } : {}),
      ...(posted === undefined ? {} : { posted }),
    });
    const step = first && STEP[first.step];
    const rest = this.#pause && { ...this.#pause, from: ticks.shown(this.#pause.from), until: ticks.shown(this.#pause.until) };
    const pause = rest && rest.until > now ? rest : undefined;
    const next = this.#next === undefined ? undefined : ticks.shown(this.#next);
    return {
      photos: {
        flow: [
          ...ended.map((photo) => ({ ...shown(photo), stage: 'caption' as const, ...(photo === this.#writing ? { writing: true } : { passed: true }) })),
          ...this.#flow
            .filter(({ id, sha256 }) => !captioned.has(id) && !(sha256 && through(sha256)))
            .map(({ id, step, picture }) => ({
              id,
              stage: STAGE[step],
              ...(picture ? { src: picture } : {}),
              ...(step === 'kept' || step === 'no_person' ? { dropped: true } : step === 'sent' ? { passed: true } : {}),
            })),
        ],
        ...(written
          ? {
              now: {
                ...shown(written),
                ...about(written),
                step: 'sent' as const,
                caption: {
                  text: written.text,
                  writing: written === this.#writing,
                  computer: computer(written.slot).name,
                  ...(written.ms === undefined
                    ? computer(written.slot).seconds === undefined
                      ? {}
                      : { seconds: computer(written.slot).seconds! }
                    : { seconds: written.ms / 1000 }),
                },
              },
            }
          : first
            ? { now: { id: first.id, step: first.step, ...(first.picture ? { src: first.picture } : {}), ...about(first) } }
            : {}),
        counts: { ...collection.counts },
        ...(this.#captions ? { uncaptioned: this.waiting } : {}),
        latest: this.#latest,
        finished: this.#finished(picture, computer),
      },
      ...(step ? { step } : {}),
      ...(pause ? { pause } : {}),
      ...(next !== undefined && next > now ? { next } : {}),
      ...(this.#heard === undefined ? {} : { heard: this.#heard }),
      // The first few say nothing about the many.
      ...(posts >= ENOUGH ? { perPost: took / posts } : {}),
    };
  }
}
