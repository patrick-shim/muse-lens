// The program that writes captions. It runs beside the app, also while the app is
// closed, and the two talk through small files in its folder.
import { chmodSync, existsSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import type { CaptionProgram, CaptionReport, GivenUp } from '../base/types';

/** The system starts a program again no sooner. */
const AGAIN = 10_000;
/** macOS ends the first start after the program was replaced, so another one follows. One that runs stays. */
const AFTER_RENEWAL = [1000, 15_000, 30_000];
const LARGEST = 1024 * 1024;
/** One caption never takes longer. After that the program was broken off in the middle. */
export const LONGEST_CAPTION = 330_000;

const whole = (value: unknown): value is number => Number.isSafeInteger(value) && (value as number) >= 0;
const text = (value: unknown, most: number): value is string => typeof value === 'string' && value.length <= most;
const record = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);
const photo = (value: Record<string, unknown>) =>
  text(value['sha256'], 64) && whole(value['slot']) && value['slot'] <= 3 && text(value['text'], 65_536);

const givenUp = (value: unknown): value is GivenUp =>
  record(value) && whole(value['id']) && (value['sha256'] === null || text(value['sha256'], 64)) && text(value['reason'], 200) &&
  text(value['text'], 65_536) && whole(value['at']);

/** `recent.json` of the program, or nothing when it says something else. */
export function parseReport(value: unknown): Omit<CaptionReport, 'away'> | undefined {
  if (!record(value) || value['v'] !== 1 || !whole(value['at']) || !whole(value['written'])) return undefined;
  const { at, written, now, done, given_up: lost, given_up_total: total, given_up_without: without } = value;
  if (!Array.isArray(done)) return undefined;
  return {
    at,
    written,
    ...(record(now) && photo(now) && whole(now['since']) ? { now: now as NonNullable<CaptionReport['now']> } : {}),
    done: done.filter(
      (entry) => record(entry) && photo(entry) && whole(entry['at']) && whole(entry['ms']) && text(entry['reason'], 200),
    ) as CaptionReport['done'],
    // An earlier program tells neither.
    ...(Array.isArray(lost) && whole(total) ? { given_up: lost.filter(givenUp), given_up_total: total, ...(whole(without) ? { given_up_without: without } : {}) } : {}),
  };
}

function readJson(path: string): unknown {
  try {
    if (statSync(path).size > LARGEST) return undefined;
    return JSON.parse(readFileSync(path, 'utf8')) as unknown;
  } catch {
    return undefined;
  }
}

/** What a small file says, read again only when it is another one. It is asked for at every change of the screen. */
class Kept<T> {
  #stamp = '';
  #value: T | undefined;

  constructor(
    readonly name: string,
    readonly parse: (value: unknown) => T,
  ) {}

  read(folder: string): T | undefined {
    const path = join(folder, this.name);
    let stamp = '';
    try {
      const { mtimeMs, size, ino } = statSync(path);
      stamp = `${mtimeMs} ${size} ${ino}`;
    } catch {
      // Not there yet.
    }
    if (stamp !== this.#stamp) {
      this.#stamp = stamp;
      this.#value = stamp ? this.parse(readJson(path)) : undefined;
    }
    return this.#value;
  }
}

/** There while the program cannot reach the server. */
const NO_SERVER = 'no-server.json';
/** The server is there, and the program could not read its answer. */
const UNREAD = 'server_unread';

/** What the owner asked for and the program has not taken yet. */
const RETRY = 'retry';

/** On Windows a file that the program reads at this moment cannot be replaced. That takes no time. */
function replace(from: string, to: string) {
  for (let tries = 1; ; tries++) {
    try {
      return renameSync(from, to);
    } catch (error) {
      if (process.platform !== 'win32' || tries === 10) throw error;
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 20);
    }
  }
}
/** Windows lets a program that runs be moved, but not replaced. The next renewal removes it. */
function makeRoom(program: string) {
  if (process.platform !== 'win32') return;
  const away = `${program}.old`;
  rmSync(away, { force: true });
  if (existsSync(program)) renameSync(program, away);
}

export class CaptionFolder implements CaptionProgram {
  readonly #recent = new Kept('recent.json', parseReport);
  readonly #away = new Kept('worker.json', (state) => record(state) && state['state'] === 'unavailable');
  readonly #unread = new Kept(NO_SERVER, (away) => record(away) && away['reason'] === UNREAD);
  #woke = 0;
  #news = 0;
  #starting = false;
  /** When the system did not start it, unless it did since. */
  #refused: number | undefined;

  constructor(
    readonly folder: string,
    readonly helpers: string,
    /** What the program is called beside the app, and in its folder. */
    readonly names: { ours: string; kept: string },
    /** Has the system start the program, unless it runs already, and tells whether it does. */
    readonly begin: () => Promise<boolean>,
    readonly starts: readonly number[] = AFTER_RENEWAL,
  ) {}

  /** Whether somebody set it up on this computer. */
  get #ready() {
    return existsSync(join(this.folder, 'config.json'));
  }

  #write(name: string, bytes: Buffer | string, mode: number) {
    const path = join(this.folder, name);
    const next = `${path}.next`;
    rmSync(next, { force: true });
    writeFileSync(next, bytes, { mode, flag: 'wx' });
    chmodSync(next, mode);
    replace(next, path);
  }

  #start() {
    if (this.#starting) return;
    this.#starting = true;
    const ended = (starts: boolean, why?: unknown) => {
      this.#starting = false;
      if (!starts && this.#refused === undefined) console.error('The system does not start the caption program', why ?? '');
      this.#refused = starts ? undefined : Date.now();
    };
    void this.begin().then(ended, (error: unknown) => ended(false, error));
  }

  /** The program of this version takes the place of an earlier one, and learns where the app is. */
  renew() {
    const ours = join(this.helpers, this.names.ours);
    if (!this.#ready || !existsSync(ours)) return;
    try {
      const bytes = readFileSync(ours);
      const { kept } = this.names;
      const installed = join(this.folder, kept);
      const replaced = existsSync(installed);
      if (!replaced || !readFileSync(installed).equals(bytes)) {
        makeRoom(installed);
        this.#write(kept, bytes, 0o700);
        // The first one is started by whoever sets it up.
        if (replaced) for (const after of this.starts) setTimeout(() => this.#start(), after).unref();
      }
      const contents = dirname(this.helpers);
      const known = join(this.folder, 'app-contents');
      if (!existsSync(known) || readFileSync(known, 'utf8') !== contents) this.#write('app-contents', contents, 0o600);
    } catch (error) {
      // The earlier one keeps writing.
      console.error('The caption program was not renewed', error);
    }
  }

  report(): CaptionReport | undefined {
    const report = this.#recent.read(this.folder);
    const away = this.#away.read(this.folder) === true;
    // It may have been started by somebody else since.
    const refused = this.#refused !== undefined && !(report && report.at > this.#refused) ? { refused: true } : {};
    const server = existsSync(join(this.folder, NO_SERVER))
      ? { no_server: true, ...(this.#unread.read(this.folder) ? { server_unread: true } : {}) }
      : {};
    if (report) return { ...report, ...server, ...refused, away, ...(existsSync(join(this.folder, RETRY)) ? { retrying: true } : {}) };
    // Before the first photo there is only the report of its state.
    return this.#ready ? { at: 0, written: 0, done: [], ...server, ...refused, away } : undefined;
  }

  retry(photos: number[] | null) {
    if (!this.#ready) return false;
    // One request after another adds up until the program takes them.
    const path = join(this.folder, RETRY);
    const before = existsSync(path) ? readJson(path) : [];
    const all = photos === null || before === null;
    const wanted = all ? null : [...new Set([...(Array.isArray(before) ? (before as number[]) : []), ...photos])];
    this.#write(RETRY, JSON.stringify(wanted), 0o600);
    this.wake(true);
    return true;
  }

  wake(news: boolean) {
    if (!this.#ready) return;
    const now = Date.now();
    try {
      // It is told even while it writes, so the newest photos come first.
      if (news) this.#write('new-photos', String(++this.#news + now), 0o600);
    } catch {
      return;
    }
    if (now - this.#woke < AGAIN) return;
    this.#woke = now;
    this.#start();
  }
}
