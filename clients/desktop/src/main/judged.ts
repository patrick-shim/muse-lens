// The photos that were judged last on this computer, small and with their score, so the
// settings can show what each choice saves with photos the owner knows.
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { PhotoChoiceState } from '../../../../server/generated/web-v1';
import type { ChoiceView, Judgement } from '../shared/view';

const HOST = 'app://muselens/judged/';
const MOST = 100;
const EXAMPLES = 9;
/** When, a count, the score in thousandths, and `out` for one that was not saved. Before
 * 0.00.14 that was not written, and the score of such a photo was always 0. */
const FILE = /^\d{13}-\d{4}-(\d{4})(-out)?\.jpg$/;

export class Judged {
  #files: string[] | undefined;
  #made = 0;
  /** The photo judged last, which is told about more than once. */
  #last = '';

  constructor(readonly folder: string) {}

  /** Newest first. */
  get #all(): string[] {
    if (!this.#files) {
      try {
        this.#files = readdirSync(this.folder)
          .filter((name) => FILE.test(name))
          .sort()
          .reverse();
      } catch {
        this.#files = [];
      }
    }
    return this.#files;
  }

  add(id: string, picture: Buffer | undefined, score: number, out = false) {
    if (id === this.#last || !picture) return;
    this.#last = id;
    const thousandths = String(Math.floor(Math.min(1, Math.max(0, score)) * 1000)).padStart(4, '0');
    const name = `${Date.now()}-${String(++this.#made % 10_000).padStart(4, '0')}-${thousandths}${out ? '-out' : ''}.jpg`;
    try {
      mkdirSync(this.folder, { recursive: true });
      writeFileSync(join(this.folder, name), picture);
      this.#files = [name, ...this.#all];
      for (const old of this.#files.splice(MOST)) rmSync(join(this.folder, old), { force: true });
    } catch {
      // Only the look of the settings depends on it.
    }
  }

  read(address: string): Buffer | undefined {
    const file = address.startsWith(HOST) ? address.slice(HOST.length) : '';
    if (!FILE.test(file)) return undefined;
    try {
      return readFileSync(join(this.folder, file));
    } catch {
      return undefined;
    }
  }

  /** Those that were not saved, so the server has them not. */
  get dropped(): Judgement[] {
    return this.#judgements(this.#all.filter((file) => FILE.exec(file)![2]));
  }

  #judgements(files: readonly string[]): Judgement[] {
    return files.map((file) => ({ src: HOST + file, score: Number(FILE.exec(file)![1]) / 1000 }));
  }

  /** What the choices mean for these photos. */
  view({ any_trace_from, person_from }: PhotoChoiceState): Pick<ChoiceView, 'examples' | 'judged'> {
    // Each choice asks for a little less than the one after it.
    const photos = this.#judgements(this.#all).sort((a, b) => a.score - b.score);
    const none = photos.filter((p) => p.score < any_trace_from);
    const unsure = photos.filter((p) => p.score >= any_trace_from && p.score < person_from);
    const sure = photos.filter((p) => p.score >= person_from);
    // A few from each side of the lines, then as many clear ones as there is room for.
    const few = <T,>(list: T[], room: number) =>
      list.length <= room ? list : Array.from({ length: room }, (_, i) => list[Math.round((i * (list.length - 1)) / Math.max(1, room - 1))]!);
    const left = few(none, Math.max(3, EXAMPLES - sure.length - Math.min(2, unsure.length)));
    const middle = few(unsure, Math.max(2, EXAMPLES - sure.length - left.length));
    const right = few(sure, EXAMPLES - left.length - middle.length);
    return {
      examples: [
        ...left.map(({ src }) => ({ src })),
        ...middle.map(({ src }) => ({ src, strictest: 'any_trace' as const })),
        ...right.map(({ src }) => ({ src, strictest: 'person' as const })),
      ],
      judged: { all: photos.length, any_trace: unsure.length + sure.length, person: sure.length },
    };
  }
}
