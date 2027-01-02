// What the app did, when and how it ended: one JSON object per line, as the server writes its
// own log, so `muselens app logs` reads both alike. Nothing secret comes here: a connection
// code, a key and the address of a caption computer are never written.
import { appendFileSync, chmodSync, closeSync, mkdirSync, openSync, readSync, renameSync, rmSync, statSync, truncateSync } from 'node:fs';
import { join } from 'node:path';
import type { HostState } from '../../host/base/types';
import { SITUATIONS } from '../../../../../ui/src/words/situations';
import type { Situation } from '../../../../../ui/src/words/words';
import type { AppView } from '../../shared/view';

/** The same bounds as the log of the server: crates/logs/src/files.rs. */
const FILE_BYTES = 10 * 1024 * 1024;
const OLDER_FILES = 9;
const KEEP = 30 * 24 * 60 * 60 * 1000;
/** One file holds no longer time, so a quiet app forgets, too. */
const FILE_TIME = KEEP / (OLDER_FILES + 1);

/** How many of the details that only the central log gets come here, too, when something goes wrong. */
const BEFORE_ERROR = 200;
/** What happens all the time. The rest is rare, and tells when the app began, changed and ended. */
const DETAILS = new Set(['activity', 'notified', 'request', 'run_changed', 'run_progress', 'window_put_away']);

export type Level = 'DEBUG' | 'INFO' | 'WARN' | 'ERROR';
export type Fields = { code: string } & Record<string, string | number | boolean | null | undefined>;

type Line = { timestamp: string; level: Level; fields: Fields };

export class Log {
  readonly #folder: string;
  readonly #limit: number;
  /** Size of the present file. Unknown before the first line and after a problem. */
  #size: number | undefined;
  /** The time of its first line. */
  #begun = 0;
  /** Lines that could not be written since the last one that was. */
  #lost: { lines: number; since: string } | undefined;
  /** The job that the engine is at, or was at last in this run: the same number as in the lines of the server. */
  job: string | undefined;
  /** Hears every line, also one that could not be written. */
  also: ((line: Line) => void) | undefined;
  /** Whether the central log gets lines like this. Then its details are not written here as well. */
  elsewhere: (level: Level) => boolean = () => false;
  #details: Line[] = [];

  constructor(folder: string, limit = FILE_BYTES) {
    this.#folder = folder;
    this.#limit = limit;
  }

  write(level: Level, fields: Fields) {
    const line: Line = { timestamp: new Date().toISOString(), level, fields };
    this.also?.(line);
    const elsewhere = this.elsewhere(level);
    if ((level === 'INFO' || level === 'DEBUG') && DETAILS.has(fields.code) && elsewhere) {
      this.#details.push(line);
      if (this.#details.length > BEFORE_ERROR) this.#details.shift();
      return;
    }
    // Once the way there is cut, nobody knows which of the last ones arrived.
    const before = level === 'ERROR' || !elsewhere ? this.#details.splice(0) : [];
    for (const each of [...before, line]) this.#write(each);
  }

  #write(line: Line) {
    try {
      if (this.#lost) this.#add({ timestamp: line.timestamp, level: 'WARN', fields: { code: 'log_lines_lost', ...this.#lost } });
      this.#lost = undefined;
      this.#add(line);
    } catch (error: unknown) {
      // A full disk passes. The work goes on without a log, which says later how much is missing.
      this.#size = undefined;
      this.#lost ??= { lines: 0, since: new Date().toISOString() };
      this.#lost.lines++;
      process.stderr.write(`The log cannot be written: ${String(error)}\n`);
    }
  }

  #add(told: Line) {
    const line = Buffer.from(JSON.stringify(told) + '\n');
    this.#size ??= this.#begin();
    if (this.#size > 0 && (this.#size + line.length > this.#limit || Date.now() - this.#begun > FILE_TIME)) {
      this.#makeRoom();
      this.#size = 0;
    }
    if (this.#size === 0) this.#begun = Date.now();
    try {
      appendFileSync(this.#file(0), line, { mode: 0o600 });
    } catch (error: unknown) {
      // The disk was full in the middle of the line.
      if (statSync(this.#file(0), { throwIfNoEntry: false })) truncateSync(this.#file(0), this.#size);
      throw error;
    }
    this.#size += line.length;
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

/** What a run does by itself, or as its owner wants it. A warning is for what somebody may have to look at. */
const calm = (situation: Situation | undefined) => situation === undefined || situation === 'pace' || SITUATIONS[situation].tone === 'ok';

const LEVELS = { info: 'INFO', warning: 'WARN', error: 'ERROR' } as const;

/** Writes what the engine and the native host tell, each line once, and how a run ended. */
export function hostInto(log: Log) {
  let last = 0;
  let ended = '';
  return ({ activity, run }: HostState) => {
    if (run.phase === 'starting') log.job = undefined;
    if (['idle', 'starting', 'working', 'stopping'].includes(run.phase)) ended = '';
    const during = run.phase !== 'idle' && !ended;
    for (const { id, level, message } of activity) {
      if (id <= last) continue;
      last = id;
      log.write(LEVELS[level], { code: 'activity', trace_id: during ? log.job : undefined, message });
    }
    if (!['idle', 'starting', 'working', 'stopping'].includes(run.phase) && ended !== `${run.phase} ${run.message}`) {
      ended = `${run.phase} ${run.message}`;
      const wanted = run.phase === 'completed' || (run.situation ? calm(run.situation) : run.phase === 'paused');
      log.write(wanted ? 'INFO' : 'WARN', { code: 'run_ended', trace_id: log.job, phase: run.phase, situation: run.situation, misfit: run.misfit, message: run.message });
    }
  };
}

/** Writes how the collection changes: its state, its profile and every finished post. */
export function runInto(log: Log) {
  let before = '';
  let state = '';
  let went = '';
  let drew = '';
  return ({ run, saved, engine, choice }: AppView) => {
    const counts = engine.photos.counts;
    // A visit left posts, so its profile has another turn after the others of its set.
    const { later } = engine.chosen ?? {};
    const goes = later ? `${later.name} ${later.posts} ${later.left}` : '';
    if (later && goes !== went) log.write('INFO', { code: 'profile_to_the_end', profile: later.name, posts: later.posts, posts_left: later.left, profiles_left: engine.chosen?.left.length });
    went = goes;
    const { drawn } = engine;
    const turn = drawn ? `${drawn.names.join()} ${drawn.left[0]}` : '';
    if (drawn && turn !== drew) log.write('INFO', { code: 'profile_turn', profile: drawn.left[0], at: drawn.at, profiles: drawn.names.join(", ") });
    drew = turn;
    const fields = {
      state: run.state,
      situation: run.situation,
      connection_problem: engine.trouble,
      profile: run.profile,
      choice: choice?.work,
      posts_done: run.postsDone,
      posts_total: run.postsTotal,
      until: run.until === undefined ? undefined : new Date(run.until).toISOString(),
    };
    const now = JSON.stringify(fields);
    if (now === before) return;
    before = now;
    const changed = `${run.state} ${run.situation} ${fields.connection_problem}` !== state;
    state = `${run.state} ${run.situation} ${fields.connection_problem}`;
    const plain = !changed || (run.state !== 'needs_you' && !fields.connection_problem && calm(run.situation));
    log.write(plain ? 'INFO' : 'WARN', {
      code: changed ? 'run_changed' : 'run_progress',
      trace_id: log.job,
      ...fields,
      saved: counts?.saved ?? saved,
      kept: counts?.kept,
      no_person: counts?.noPerson,
      captioned: counts?.captioned,
      failed: engine.facts?.failed,
    });
  };
}
