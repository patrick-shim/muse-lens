// Reads what another program adds to its log file. The caption program works also while the app
// is closed, so where the reading ended is kept: the time of the last line that was taken.
import { open, readFile, stat, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import type { KeptLine } from './kept-line';

const EVERY = 10_000;
/** After a long time without the app only the end is read. */
const MOST = 2 * 1024 * 1024;

export class Follow {
  #after: string | undefined;
  /** Up to here the present file was read. Unknown at the start and when another one took its place. */
  #at: number | undefined;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #closed = false;

  constructor(
    readonly folder: string,
    readonly source: string,
    /** The file that keeps the time. */
    readonly mark: string,
    readonly take: (line: KeptLine) => void,
  ) {}

  start() {
    this.#timer = setTimeout(() => void this.look().finally(() => this.#closed || this.start()), EVERY).unref();
  }
  close() {
    this.#closed = true;
    clearTimeout(this.#timer);
  }

  /** What came since the last time. It never fails: what cannot be read now is read later. */
  async look(): Promise<void> {
    try {
      this.#after ??= await this.#kept();
      const before = this.#after;
      const present = join(this.folder, `${this.source}.jsonl`);
      const size = (await stat(present).catch(() => undefined))?.size ?? 0;
      if (this.#at !== undefined && size === this.#at) return;
      if (this.#at === undefined || size < this.#at) {
        await this.#read(join(this.folder, `${this.source}.1.jsonl`), undefined);
        this.#at = await this.#read(present, undefined);
      } else this.#at = await this.#read(present, this.#at);
      if (this.#after !== before) await writeFile(this.mark, this.#after, { mode: 0o600 });
    } catch {
      this.#at = undefined;
    }
  }

  /** What was written before the app first looked is old. */
  async #kept() {
    const kept = await readFile(this.mark, 'utf8').catch(() => '');
    if (!Number.isNaN(Date.parse(kept))) return kept;
    const now = new Date().toISOString();
    await writeFile(this.mark, now, { mode: 0o600 });
    return now;
  }

  /** Returns where the last whole line ended. */
  async #read(path: string, from: number | undefined): Promise<number> {
    const file = await open(path, 'r').catch(() => undefined);
    if (!file) return 0;
    try {
      const { size } = await file.stat();
      const start = Math.max(from ?? 0, size - MOST);
      const bytes = Buffer.alloc(size - start);
      const { bytesRead } = await file.read(bytes, 0, bytes.length, start);
      const end = bytes.lastIndexOf(10, bytesRead - 1) + 1;
      for (const text of bytes.toString('utf8', 0, end).split('\n')) {
        const line = parsed(text);
        if (!line || !later(line.timestamp, this.#after!)) continue;
        this.#after = line.timestamp;
        this.take(line);
      }
      return start + end;
    } finally {
      await file.close();
    }
  }
}

/** The other program writes microseconds, which a `Date` does not have. */
const later = (one: string, other: string) => one.padEnd(27, '0').replace('Z', '0') > other.padEnd(27, '0').replace('Z', '0');

function parsed(text: string): KeptLine | undefined {
  try {
    const { timestamp, level, fields } = JSON.parse(text) as KeptLine;
    return typeof timestamp === 'string' && typeof level === 'string' && typeof fields === 'object' && fields ? { timestamp, level, fields } : undefined;
  } catch {
    return undefined;
  }
}
