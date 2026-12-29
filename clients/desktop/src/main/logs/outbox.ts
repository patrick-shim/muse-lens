// The lines that the server does not have yet. They wait in a folder of bounded size, in files
// that are each sent as one request. Nobody waits for it: a line is put into memory, and what
// cannot be kept is only counted. When there is no more room the oldest details go first, then
// the oldest warnings and errors.
import { appendFileSync, mkdirSync } from 'node:fs';
import { appendFile, mkdir, readFile, readdir, rm, stat, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { reaches, type LogLine } from './line';

/** The server takes 256 KB and 1,000 lines at once. The rest of the request needs a little, too. */
const BATCH_BYTES = 250 * 1024;
const BATCH_LINES = 1_000;
const MEMORY_BYTES = 1024 * 1024;
const SOON = 1_000;
const EARLY_BYTES = 64 * 1024;
const NAME = /^(\d{13})\.(important|detail)\.jsonl$/;
const LOST = 'lost';

type Kind = 'important' | 'detail';
type Part = { number: number; kind: Kind; bytes: number };
type Waiting = { kind: Kind; text: string; bytes: number };
/** `broken` lines are among the `dropped`. `more` says that others wait since the same moment. */
export type Batch = { part: Part; lines: LogLine[]; broken: number; dropped: number; more: boolean };

const kindOf = ({ level }: LogLine): Kind => (level === 'warn' || level === 'error' ? 'important' : 'detail');
const nameOf = ({ number, kind }: Part) => `${String(number).padStart(13, '0')}.${kind}.jsonl`;

export class Outbox {
  /** Bytes that may wait on the disk. */
  keep: number;
  /** Less than this is not kept. */
  level: LogLine['level'] = 'info';
  #memory: Waiting[] = [];
  #memoryBytes = 0;
  #parts: Part[] | undefined;
  /** The file of each kind that still grows, with its number of lines. */
  #open: { [K in Kind]?: { part: Part; lines: number } } = {};
  #next = 0;
  /** Files from here on are younger than the first request of this round. */
  #round = 0;
  #lost = 0;
  #lostWritten = 0;
  #sending: Part | undefined;
  #queue: Promise<unknown> = Promise.resolve();
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    readonly folder: string,
    keep = 20 * 1024 * 1024,
  ) {
    this.keep = keep;
  }

  /** Never fails and never waits. */
  add(line: LogLine) {
    if (!reaches(line.level, this.level)) return;
    const text = `${JSON.stringify(line)}\n`;
    const bytes = Buffer.byteLength(text);
    if (this.#memoryBytes + bytes > MEMORY_BYTES) {
      this.#lost++;
      return;
    }
    this.#memory.push({ kind: kindOf(line), text, bytes });
    this.#memoryBytes += bytes;
    if (this.#memoryBytes >= EARLY_BYTES) void this.flush();
    else
      this.#timer ??= setTimeout(() => void this.flush(), SOON).unref();
  }

  /** Puts on the disk what is only in memory. */
  flush(): Promise<void> {
    clearTimeout(this.#timer);
    this.#timer = undefined;
    return this.#inTurn(() => this.#write());
  }

  /** The app ends now. What is in memory goes to a file of its own, which the next start finds. */
  close() {
    clearTimeout(this.#timer);
    const rest = this.#take();
    if (!rest.length) return;
    try {
      mkdirSync(this.folder, { recursive: true, mode: 0o700 });
      for (const kind of ['important', 'detail'] as const) {
        const text = rest.filter((line) => line.kind === kind).map((line) => line.text).join('');
        // The files of this run began earlier, so a write that is still under way stays whole.
        if (text) appendFileSync(join(this.folder, nameOf({ number: Date.now(), kind, bytes: 0 })), text, { mode: 0o600 });
      }
    } catch {
      // The app ends all the same.
    }
  }

  /** The oldest lines, warnings and errors before details. They stay until `sent` or `refused`. */
  next(): Promise<Batch | undefined> {
    return this.#inTurn(async () => {
      await this.#write();
      const parts = await this.#known();
      this.#round ||= this.#next;
      for (;;) {
        const part = parts.find((one) => one.kind === 'important') ?? parts[0];
        if (!part) break;
        if (this.#open[part.kind]?.part === part) delete this.#open[part.kind];
        const { lines, broken } = await this.#read(part);
        if (lines.length) {
          this.#sending = part;
          const more = parts.some((other) => other !== part && other.number < this.#round);
          if (!more) this.#round = 0;
          return { part, lines, broken, dropped: this.#lost + broken, more };
        }
        this.#lost += broken;
        await this.#remove(part);
      }
      this.#round = 0;
      return undefined;
    });
  }

  /** The server has them. */
  sent({ part, broken, dropped }: Batch): Promise<void> {
    return this.#inTurn(async () => {
      this.#sending = undefined;
      this.#lost -= dropped - broken;
      await this.#remove(part);
      await this.#keepCount();
    });
  }
  /** The server will never take them. */
  refused({ part, lines, broken }: Batch): Promise<void> {
    return this.#inTurn(async () => {
      this.#sending = undefined;
      this.#lost += lines.length + broken;
      await this.#remove(part);
      await this.#keepCount();
    });
  }
  /** They are tried again later. Until then they may have to make room. */
  later() {
    this.#sending = undefined;
  }

  /** What waits on the disk, and how many lines were lost since the server last heard of it. */
  get state() {
    return { bytes: (this.#parts ?? []).reduce((sum, { bytes }) => sum + bytes, 0) + this.#memoryBytes, lost: this.#lost };
  }

  #inTurn<T>(work: () => Promise<T>): Promise<T | undefined> {
    const done = this.#queue.then(work).catch(() => undefined);
    this.#queue = done;
    return done;
  }
  #take() {
    const taken = this.#memory;
    this.#memory = [];
    this.#memoryBytes = 0;
    return taken;
  }

  async #known(): Promise<Part[]> {
    if (this.#parts) return this.#parts;
    await mkdir(this.folder, { recursive: true, mode: 0o700 });
    const parts: Part[] = [];
    for (const name of await readdir(this.folder)) {
      const [, number, kind] = NAME.exec(name) ?? [];
      if (number) parts.push({ number: Number(number), kind: kind as Kind, bytes: (await stat(join(this.folder, name))).size });
    }
    parts.sort((a, b) => a.number - b.number);
    const lost = Number(await readFile(join(this.folder, LOST), 'utf8').catch(() => '0'));
    if (Number.isSafeInteger(lost) && lost > 0) this.#lost += this.#lostWritten = lost;
    this.#next = Math.max(Date.now(), (parts.at(-1)?.number ?? 0) + 1);
    return (this.#parts = parts);
  }

  async #write() {
    const lines = this.#take();
    for (const kind of ['important', 'detail'] as const) {
      const mine = lines.filter((line) => line.kind === kind);
      while (mine.length) {
        const chunk: Waiting[] = [];
        let bytes = 0;
        try {
          const parts = await this.#known();
          let open = this.#open[kind];
          if (open && (open.lines >= BATCH_LINES || open.part.bytes + mine[0]!.bytes > BATCH_BYTES)) open = undefined;
          if (!open) {
            open = { part: { number: this.#next++, kind, bytes: 0 }, lines: 0 };
            this.#open[kind] = open;
            parts.push(open.part);
          }
          do {
            bytes += mine[0]!.bytes;
            chunk.push(mine.shift()!);
          } while (mine.length && open.lines + chunk.length < BATCH_LINES && open.part.bytes + bytes + mine[0]!.bytes <= BATCH_BYTES);
          await appendFile(join(this.folder, nameOf(open.part)), chunk.map((line) => line.text).join(''), { mode: 0o600 });
          open.part.bytes += bytes;
          open.lines += chunk.length;
        } catch {
          // A full disk passes. Half a line may be at the end of that file, so another one begins.
          delete this.#open[kind];
          this.#lost += chunk.length + mine.length;
          break;
        }
      }
    }
    await this.#makeRoom();
    await this.#keepCount();
  }

  async #makeRoom() {
    const parts = this.#parts ?? [];
    let bytes = parts.reduce((sum, part) => sum + part.bytes, 0);
    while (bytes > this.keep) {
      const free = parts.filter((part) => part !== this.#sending);
      const oldest = free.find((part) => part.kind === 'detail') ?? free[0];
      if (!oldest) return;
      const { lines, broken } = await this.#read(oldest);
      this.#lost += lines.length + broken;
      if (this.#open[oldest.kind]?.part === oldest) delete this.#open[oldest.kind];
      bytes -= oldest.bytes;
      await this.#remove(oldest);
    }
  }

  /** A line that a power cut left half written is no line any more. */
  async #read(part: Part) {
    const text = await readFile(join(this.folder, nameOf(part)), 'utf8').catch(() => '');
    const lines: LogLine[] = [];
    let broken = 0;
    for (const line of text.split('\n')) {
      if (!line) continue;
      try {
        lines.push(JSON.parse(line) as LogLine);
      } catch {
        broken++;
      }
    }
    return { lines, broken };
  }
  async #remove(part: Part) {
    const at = this.#parts?.indexOf(part) ?? -1;
    if (at >= 0) this.#parts!.splice(at, 1);
    await rm(join(this.folder, nameOf(part)), { force: true });
  }
  async #keepCount() {
    if (this.#lost === this.#lostWritten) return;
    await writeFile(join(this.folder, LOST), String(this.#lost), { mode: 0o600 });
    this.#lostWritten = this.#lost;
  }
}
