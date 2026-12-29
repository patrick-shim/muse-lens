// Photos that the server hands out, judged on this computer so the owner sees what a line for
// doubtful ones would keep. The engine asks the server and the detector. Here is what it told,
// until the next trial or the end of the app.
import { spawn, type ChildProcess } from 'node:child_process';
import { readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import type { Judgement, TrialView } from '../../shared/view';

const HOST = 'app://muselens/trial/';
const FILE = /^\d{1,19}\.jpg$/;
/** The number of a photo on the server, or nothing for one that was only judged here. */
export const photoOf = (address: string) => {
  const found = address.startsWith(HOST) && /\/(\d+)\.jpg$/.exec(address);
  return found ? Number(found[1]) : undefined;
};
/** The screen hears of new photos so often at most. */
const EVERY = 400;

export type TrialNeeds = {
  engine: string;
  processor: string;
  resources: string;
  /** For the pictures. They are the owner's photos, so they go with the trial. */
  folder: string;
  enrolled: () => string | null;
  /** How a trial ended, for the log. */
  ended: (facts: { photos: number; judged: number; skipped: number; result: string; elapsed_ms: number }) => void;
};

type News = { type: string; all: number; score: number; file: string; why: string | null };
/** Nothing of a line that was cut off when the engine ended. */
function read(line: string): Partial<News> & { type: string } {
  try {
    return JSON.parse(line) as News;
  } catch {
    return { type: 'broken' };
  }
}

export class PhotoTrial {
  readonly #needs: TrialNeeds;
  #child: ChildProcess | undefined;
  /** Writes down that the app ended during the trial. */
  #cutOff: () => void = () => undefined;
  #run = 0;
  #view: TrialView | undefined;
  #photos: Judgement[] = [];
  #telling: ReturnType<typeof setTimeout> | undefined;
  /** Hears that there is something new to show. */
  changed: () => void = () => undefined;

  constructor(needs: TrialNeeds) {
    this.#needs = needs;
    this.#clear();
  }

  get view(): TrialView | undefined {
    return this.#view;
  }

  /** The highest score first. */
  get photos(): readonly Judgement[] {
    return this.#photos;
  }

  /** False while one is going on. */
  start(count: number): boolean {
    if (this.#child) return false;
    const { engine, processor, resources, folder, enrolled } = this.#needs;
    const run = ++this.#run;
    const began = Date.now();
    const view: TrialView = { state: 'looking', judged: 0, skipped: 0 };
    this.#view = view;
    this.#photos = [];
    const child = spawn(engine, ['--try-photos'], { windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'] });
    this.#child = child;
    let why = 'failed';
    const record = (result: string) =>
      this.#needs.ended({ photos: view.all ?? 0, judged: view.judged, skipped: view.skipped, result, elapsed_ms: Date.now() - began });
    this.#cutOff = () => record('closed');
    const end = () => {
      if (this.#child !== child) return;
      this.#child = undefined;
      view.state = 'ended';
      if (view.stopped) why = '';
      if (why) view.why = why;
      record(view.stopped ? 'stopped' : why || 'done');
      this.#tell(true);
    };
    child.on('error', (error) => {
      console.error(error);
      end();
    });
    createInterface(child.stdout!)
      .on('line', (line) => {
        if (this.#child !== child || view.stopped) return;
        const news = read(line);
        if (news.type === 'found') view.all = news.all!;
        else if (news.type === 'skipped') view.skipped += 1;
        else if (news.type === 'photo') {
          view.judged += 1;
          this.#add({ src: `${HOST}${run}/${news.file}`, score: news.score! });
        } else if (news.type === 'end') why = news.why ?? '';
        this.#tell();
      })
      // After the last line, and after the program has ended.
      .on('close', end);
    child.stdin!.on('error', () => undefined);
    child.stdin!.end(JSON.stringify({ bootstrap: enrolled(), count, processor, resources, folder }));
    this.#tell(true);
    return true;
  }

  /** What was judged so far stays. */
  stop(): boolean {
    if (!this.#child || !this.#view) return false;
    this.#view.stopped = true;
    this.#child.kill();
    return true;
  }

  read(address: string): Buffer | undefined {
    const [run, file, ...more] = address.startsWith(HOST) ? address.slice(HOST.length).split('/') : [];
    if (run !== String(this.#run) || !file || more.length || !FILE.test(file)) return undefined;
    try {
      return readFileSync(join(this.#needs.folder, file));
    } catch {
      return undefined;
    }
  }

  close() {
    clearTimeout(this.#telling);
    const child = this.#child;
    this.#child = undefined;
    if (child) {
      this.#cutOff();
      child.kill();
    }
    this.#clear();
  }

  #add(photo: Judgement) {
    let [from, to] = [0, this.#photos.length];
    while (from < to) {
      const middle = (from + to) >> 1;
      if (this.#photos[middle]!.score >= photo.score) from = middle + 1;
      else to = middle;
    }
    this.#photos.splice(from, 0, photo);
  }

  #tell(now = false) {
    if (now) {
      clearTimeout(this.#telling);
      this.#telling = undefined;
      this.changed();
    } else
      this.#telling ??= setTimeout(() => {
        this.#telling = undefined;
        this.changed();
      }, EVERY);
  }

  #clear() {
    try {
      // On Windows a program that is just ending still holds its files for a moment.
      rmSync(this.#needs.folder, { recursive: true, force: true, maxRetries: 4, retryDelay: 100 });
    } catch (error: unknown) {
      // The next trial clears it, too.
      console.error(error);
    }
  }
}
