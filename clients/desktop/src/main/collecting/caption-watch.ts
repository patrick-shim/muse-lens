// Watches the program that writes captions, and calls it when photos wait and nobody writes.
import type { Host } from '../../host/base/types';
import { LONGEST_CAPTION } from '../../host/captions/program';
import type { Library } from '../server/library';
import type { PhotoFeed } from '../photos/photos';

/** After this many calls without an answer the program is called less often, but never given up. */
const CALLS = 20;
const SELDOM = 300;
/** Caption computers that went away are looked for again after so many looks. */
const AWAY = 60;
/** Photos sent last may still be on their way through the server. */
const THROUGH = 120_000;

type Parts = {
  photos: PhotoFeed;
  library: Library;
  /** The numbers of the collection have changed. */
  touched(): void;
};

export class CaptionWatch {
  readonly #parts: Parts;
  #sentAt = 0;
  #looked = '';
  #calls = 0;
  #away = 0;

  constructor(parts: Parts) {
    this.#parts = parts;
  }

  /** A photo is on the server, and wants its caption. */
  sent(host: Host | undefined) {
    this.#sentAt = Date.now();
    this.#calls = 0;
    host?.captions?.wake(true);
  }

  /** Whether there is something new to show. */
  look({ captions, controller }: Host, running: boolean, ready: boolean): boolean {
    if (!captions) return false;
    const { photos, library, touched } = this.#parts;
    const report = captions.report();
    const changed = photos.captions(report);
    const waiting = photos.waiting;
    if (report) library.wrote(report.written);
    if (changed) {
      touched();
      this.#calls = 0;
      if (ready) void library.look(true);
    }
    if (waiting > 0 && !running && library.counts?.waiting === 0 && Date.now() - this.#sentAt > THROUGH && photos.settled())
      touched();
    // It looks for photos by itself only now and then.
    const writing = !!report?.now && Date.now() - report.now.since < LONGEST_CAPTION;
    if (writing) this.#calls = this.#away = 0;
    else if (report && (waiting > 0 || (library.counts?.waiting ?? 0) > (report.given_up_without ?? report.given_up_total ?? 0))) {
      if (!report.away) this.#away = 0;
      else if (this.#away++ % AWAY === 0) controller.captions.refresh();
      const every = this.#calls < CALLS * 10 ? 10 : report.away ? AWAY : SELDOM;
      if (this.#calls++ % every === 0) captions.wake(false);
    }
    const looks = report ? [report.at, report.written, report.away, report.refused, report.no_server, report.server_unread, report.now?.sha256, report.now?.text.length, report.given_up_total, report.given_up_without, report.retrying].join() : '';
    if (looks === this.#looked && !changed) return false;
    this.#looked = looks;
    return true;
  }
}
