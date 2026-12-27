// What the app did, when and how it ended: one JSON object per line, as the server writes its
// own log, so `muselens app logs` reads both alike. Nothing secret comes here: a connection
// code, a key and the address of a caption computer are never written.
import { appendFileSync, chmodSync, closeSync, mkdirSync, openSync, readSync, renameSync, rmSync, statSync } from 'node:fs';
import { join } from 'node:path';
import type { HostState } from '../host/types';
import type { AppView } from '../shared/view';

/** The same bounds as the log of the server: crates/logs/src/files.rs. */
const FILE_BYTES = 10 * 1024 * 1024;
const OLDER_FILES = 9;
const KEEP = 30 * 24 * 60 * 60 * 1000;
/** One file holds no longer time, so a quiet app forgets, too. */
const FILE_TIME = KEEP / (OLDER_FILES + 1);

export type Level = 'DEBUG' | 'INFO' | 'WARN' | 'ERROR';
export type Fields = { code: string } & Record<string, string | number | boolean | null | undefined>;

export class Log {
  readonly #folder: string;
  readonly #limit: number;
  /** Size of the present file. Unknown before the first line and after a problem. */
  #size: number | undefined;
  /** The time of its first line. */
  #begun = 0;

  constructor(folder: string, limit = FILE_BYTES) {
    this.#folder = folder;
    this.#limit = limit;
  }

  write(level: Level, fields: Fields) {
    const line = Buffer.from(JSON.stringify({ timestamp: new Date().toISOString(), level, fields }) + '\n');
    try {
      this.#size ??= this.#begin();
      if (this.#size > 0 && (this.#size + line.length > this.#limit || Date.now() - this.#begun > FILE_TIME)) {
        this.#makeRoom();
        this.#size = 0;
      }
      if (this.#size === 0) this.#begun = Date.now();
      appendFileSync(this.#file(0), line, { mode: 0o600 });
      this.#size += line.length;
    } catch (error: unknown) {
      // A full disk passes. The work goes on without a log.
      this.#size = undefined;
      process.stderr.write(`The log cannot be written: ${String(error)}\n`);
    }
  }

  #file(older: number) {
    return join(this.#folder, older ? `app.${older}.jsonl` : 'app.jsonl');
  }
  #begin(): number {
    mkdirSync(this.#folder, { recursive: true, mode: 0o700 });
    if (process.platform !== 'win32') chmodSync(this.#folder, 0o700);
    this.#forgetOld();
    const size = statSync(this.#file(0), { throwIfNoEntry: false })?.size ?? 0;
    // A first line that tells no time counts as old.
    if (size > 0) this.#begun = Date.parse(/"timestamp":"([^"]+)"/.exec(this.#firstLine())?.[1] ?? '') || 0;
    return size;
  }
  #firstLine() {
    const file = openSync(this.#file(0), 'r');
    try {
      const start = Buffer.alloc(200);
      return start.toString('utf8', 0, readSync(file, start));
    } finally {
      closeSync(file);
    }
  }
  #makeRoom() {
    for (let number = OLDER_FILES - 1; number >= 0; number--)
      if (statSync(this.#file(number), { throwIfNoEntry: false })) renameSync(this.#file(number), this.#file(number + 1));
    this.#forgetOld();
  }
  #forgetOld() {
    for (let number = 1; number <= OLDER_FILES; number++) {
      const changed = statSync(this.#file(number), { throwIfNoEntry: false })?.mtimeMs;
      if (changed !== undefined && Date.now() - changed > KEEP - FILE_TIME) rmSync(this.#file(number), { force: true });
    }
  }
}

const LEVELS = { info: 'INFO', warning: 'WARN', error: 'ERROR' } as const;

/** Writes what the engine and the native host tell, each line once, and how a run ended. */
export function hostInto(log: Log) {
  let last = 0;
  let ended = '';
  return ({ activity, run }: HostState) => {
    for (const { id, level, message } of activity) {
      if (id <= last) continue;
      last = id;
      log.write(LEVELS[level], { code: 'activity', message });
    }
    if (['idle', 'starting', 'working', 'stopping'].includes(run.phase)) ended = '';
    else if (ended !== `${run.phase} ${run.message}`) {
      ended = `${run.phase} ${run.message}`;
      log.write(run.phase === 'completed' ? 'INFO' : 'WARN', { code: 'run_ended', phase: run.phase, situation: run.situation, message: run.message });
    }
  };
}

/** Writes how the collection changes: its state, its profile and every finished post. */
export function runInto(log: Log) {
  let before = '';
  let state = '';
  return ({ run, saved, engine, choice }: AppView) => {
    const counts = engine.photos.counts;
    const fields = {
      state: run.state,
      situation: run.situation,
      connection_problem: engine.trouble,
      profile: run.profile,
      photos: choice?.work,
      posts_done: run.postsDone,
      posts_total: run.postsTotal,
      until: run.until === undefined ? undefined : new Date(run.until).toISOString(),
    };
    const now = JSON.stringify(fields);
    if (now === before) return;
    before = now;
    const changed = `${run.state} ${run.situation} ${fields.connection_problem}` !== state;
    state = `${run.state} ${run.situation} ${fields.connection_problem}`;
    const calm = !changed || (run.state !== 'needs_you' && !fields.connection_problem && !run.situation);
    log.write(calm ? 'INFO' : 'WARN', {
      code: changed ? 'run_changed' : 'run_progress',
      ...fields,
      saved: counts?.saved ?? saved,
      kept: counts?.kept,
      no_person: counts?.noPerson,
      captioned: counts?.captioned,
      failed: engine.facts?.failed,
    });
  };
}
