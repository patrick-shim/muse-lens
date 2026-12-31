// The updates of this app. It asks the engine now and then whether the server has a newer
// release, and lets a copy of the engine replace the app at a moment that disturbs nobody.
// What a release is, whether it is genuine and the replacing itself is all in the engine.
import { type ChildProcess, execFile, spawn } from 'node:child_process';
import { chmodSync, closeSync, existsSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import type { Socket } from 'node:net';
import { join } from 'node:path';
import type { UpdateEnd, UpdateView } from '../../shared/view';
import { ended, type Last, note, type Problem, read, UpdateHistory, WHY } from './update-history';
import { notesOf } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
/** As often as the server itself looks, or the screen would call an old version the newest. */
const LOOK_EVERY = 3 * MINUTE;
/** The server is getting a version ready, which takes some minutes. */
const COMING_EVERY = MINUTE;
const HOUR = 60 * MINUTE;
const TRIES = 3;
/** The first time it may only have been a bad moment. */
const rest = ({ failures }: Pick<Last, 'failures'>) => (failures > 1 ? DAY : HOUR);

type Look = 'none' | 'latest' | 'coming' | 'off' | 'failed';
/** `asks`: the system will ask the owner something afterwards, so the owner has to be there. */
type Offer = { build: number; version: string; notes: string[]; notes_en: string[]; asks: boolean };
export type Needs = {
  /** The engine beside the app, the installed app and its data folder. */
  engine: string;
  app: string;
  data: string;
  build: number;
  /** The connection file, once this computer is connected. */
  enrolled(): string | null;
  /** A run or captions are at work. `captions` cannot be paused. */
  work(): 'none' | 'run' | 'captions';
  makeWay(): void;
  /** The owner is at the computer just now. */
  inUse(): boolean;
  /** Whether the window is on screen, so that the new version looks the same. */
  visible(): boolean;
  /** The owner wants the window out of the way at a start that nobody asked for. */
  startsAway(): boolean;
  /** The app closes for a version that the owner pressed for, and comes back by itself. */
  leaves(version: string): void;
  /** A version is here that only the owner's click installs. */
  asks(version: string): void;
  /** The version could not be put in place, and only the owner can change that. */
  gaveUp(version: string, why: string): void;
  log(level: 'INFO' | 'WARN', fields: { code: string } & Record<string, string | number | undefined>): void;
  quit(): void;
  changed(): void;
  now?(): number;
};

type Answer = { state?: string; problem?: string } & Partial<Offer>;
/** Trying again by itself changes nothing about these. */
const FOR_OWNER: readonly Problem[] = ['no_space', 'not_allowed'];
/** What the system said when not even the attempt could begin. */
export function reason(error: unknown, system = process.platform): Problem {
  const { code, syscall } = (error ?? {}) as NodeJS.ErrnoException;
  // This is what Node.js makes of ERROR_ELEVATION_REQUIRED. A plain refusal is EPERM there.
  if (system === 'win32' && code === 'EACCES' && syscall?.startsWith('spawn')) return 'needs_administrator';
  switch (code) {
    case 'ENOSPC':
    case 'EDQUOT':
      return 'no_space';
    case 'EACCES':
    case 'EPERM':
    case 'EROFS':
      return 'not_allowed';
    default:
      return 'not_installed';
  }
}
function parsed(line: string | undefined): Answer | undefined {
  try {
    return JSON.parse(line ?? '') as Answer;
  } catch {
    return undefined;
  }
}

export class Updater {
  readonly #needs: Needs;
  readonly #folder: string;
  readonly #helper: string;
  readonly #history: UpdateHistory;
  #offer: Offer | undefined;
  /** The build of the server when it last told it. */
  #server: number | undefined;
  /** Why the last attempt did not even begin, and from when another one may. */
  #cannot: { why: Problem; until: number } | undefined;
  /** How often in a row it did not begin. A run stops for each attempt, so they get rare. */
  #unbegun = 0;
  /** The build that the owner clicked. The click counts for no other one. */
  #wanted: number | undefined;
  /** The window was there when the owner pressed. It may be put away while work still ends. */
  #watched = false;
  #installing = false;
  #closed = false;
  #nextLook = 0;
  /** What the last look said. */
  #looked: Look = 'none';
  /** The last look got no good answer. */
  #away = false;
  /** Why it failed, and what the log knows already. */
  #trouble: string | undefined;
  #logged: string | undefined;
  /** The release whose bytes are on their way. */
  #fetching: string | undefined;
  /** The version that the server is getting ready. */
  #coming: string | undefined;
  #looking: ChildProcess | undefined;
  #timer: ReturnType<typeof setInterval> | undefined;
  /** This start is the trial of a new version, until the server answered. */
  #trial = false;
  /** The owner asked whether there is a new version, and that is being looked up. */
  #asked = false;

  constructor(needs: Needs) {
    this.#needs = needs;
    this.#folder = `${needs.data}-updates`;
    this.#history = new UpdateHistory(this.#file('ends.json'));
    // Windows takes a program for a setup when its name tells of updates, and asks for an administrator.
    this.#helper = join(this.#folder, process.platform === 'win32' ? 'muselens-renew.exe' : 'muselens-update');
  }

  /** As early as possible, or a new version counts as one that does not start. */
  begin() {
    if (!existsSync(this.#file('trial.json'))) return;
    this.#trial = read<{ build: number }>(this.#file('trial.json'))?.build === this.#needs.build;
    this.#note('running', String(process.pid));
    // After a power cut nobody else decides about the trial, and nobody waits for a window.
    // Otherwise this ends at once.
    this.#start(['--resume', '--hidden']).on('error', console.error);
  }

  start(every = MINUTE / 2, first = MINUTE) {
    this.#nextLook = this.#now() + first;
    const last = this.#last();
    if (last) this.#history.add(last, this.#needs.build);
    this.#timer = setInterval(() => {
      // Whatever goes wrong here is no reason to disturb the owner.
      try {
        this.tick();
      } catch (error: unknown) {
        console.error('The look for updates failed', error);
      }
    }, every);
    this.#timer.unref();
  }

  /** The server answered this version, so it works. */
  connected() {
    if (!this.#trial) return;
    this.#trial = false;
    this.#note('works', String(this.#needs.build));
  }

  /** A server that was just renewed has the app that belongs to it soon after. */
  server(build: number | undefined) {
    if (!build || build === this.#server) return;
    if (this.#server) this.#nextLook = Math.min(this.#nextLook, this.#now());
    this.#server = build;
  }

  close() {
    if (this.#closed) return;
    this.#closed = true;
    clearInterval(this.#timer);
    // Setup refuses to work while a program of the app runs.
    this.#looking?.kill();
    if (this.#trial) this.#note('closed', '');
  }

  /** The owner does not want to wait for a good moment. */
  install() {
    this.#wanted = this.#offer?.build;
    this.#watched = this.#needs.visible();
    this.consider();
  }

  /** The owner does not want to wait for the next look. Returns whether one is under way. */
  check(): boolean {
    if (!this.#needs.enrolled() || this.#closed || existsSync(this.#file('trial.json'))) return false;
    this.#asked = true;
    this.look();
    this.#asked = !!this.#looking;
    this.#needs.changed();
    return this.#asked;
  }

  /** How the last updates ended, the newest first. */
  get ended(): readonly UpdateEnd[] {
    return this.#history.list;
  }
  /** What the owner should read when this version runs again in place of a new one. */
  returned(): string | undefined {
    const last = this.#last();
    if (!last?.problem) return undefined;
    const { title, text } = ended(last);
    return `${title}. ${text}`;
  }

  tick() {
    this.#tellEnd();
    if (this.#closed || existsSync(this.#file('trial.json'))) return;
    if (this.#now() >= this.#nextLook) this.look();
    this.consider();
  }

  look() {
    const connection = this.#needs.enrolled();
    if (this.#looking || !connection || this.#closed) return;
    this.#nextLook = this.#now() + LOOK_EVERY;
    try {
      mkdirSync(this.#folder, { recursive: true, mode: 0o700 });
    } catch (error: unknown) {
      return console.error(error);
    }
    this.#looking = execFile(
      this.#needs.engine,
      ['update-look', connection, this.#folder],
      { windowsHide: true, maxBuffer: 1024 * 1024 },
      (error, output) => {
        this.#looking = undefined;
        this.#asked = false;
        this.#fetching = undefined;
        if (this.#closed) return;
        this.answered(error ? undefined : output);
      },
    );
    let said = '';
    this.#looking.stdout?.on('data', (part: Buffer | string) => {
      said += part;
      if (this.#fetching || !said.includes('\n')) return;
      const first = parsed(said.slice(0, said.indexOf('\n')));
      if (first?.state !== 'fetching') return;
      this.#fetching = first.version;
      // Its files made room for this one, which may not come.
      this.#offer = undefined;
      this.#needs.changed();
    });
  }

  /** What the engine found. A failed look changes nothing, the next one comes soon. */
  answered(output: string | undefined) {
    // The last line counts. One before it tells of a release that is being fetched.
    const answer = parsed(output?.trim().split('\n').at(-1)) ?? {};
    this.#trouble = answer.problem;
    this.#away = !answer.state || answer.state === 'failed';
    // Also after no answer: a server that is being replaced has the new version soon after.
    const soon = answer.state === 'coming' || this.#coming !== undefined;
    this.#coming = answer.state === 'coming' ? answer.version : undefined;
    if (soon) this.#nextLook = this.#now() + COMING_EVERY;
    this.#looked = answer.state === 'none' ? 'latest' : this.#coming ? 'coming' : answer.state === 'off' ? 'off' : 'failed';
    if (answer.state === 'ready' && answer.build && answer.version)
      this.#offer = { build: answer.build, version: answer.version, notes: answer.notes ?? [], notes_en: answer.notes_en ?? [], asks: !!answer.asks };
    else if (answer.state === 'none' || answer.state === 'off' || this.#coming) this.#offer = undefined;
    else {
      // The same file would be fetched again and again.
      if (answer.problem === 'not_genuine') this.#nextLook = this.#now() + 6 * 60 * MINUTE;
    }
    this.#logLook(answer);
    this.#needs.changed();
    this.#tell();
    this.consider();
  }

  /** Once for each version, or nobody would know before the settings are opened. */
  #tell() {
    const offer = this.#offer;
    if (!offer?.asks || read<number>(this.#file('asked')) === offer.build) return;
    this.#note('asked', String(offer.build));
    this.#needs.asks(offer.version);
  }

  /** The same news with every look would fill the log. */
  #logLook({ state = 'failed', version, build, problem }: Answer) {
    const news = [state, build, problem].join(' ');
    if (news === this.#logged) return;
    this.#logged = news;
    this.#needs.log(state === 'failed' ? 'WARN' : 'INFO', { code: 'update_looked', state, version, build, problem: state === 'failed' ? (problem ?? 'no_answer') : undefined });
  }

  /** How an update ended is known when the version that stays runs again. Once for each end. */
  #tellEnd() {
    const last = this.#last();
    if (!last) return;
    this.#history.add(last, this.#needs.build);
    if (read<string>(this.#file('told')) === last.at) return;
    this.#note('told', JSON.stringify(last.at));
    const { version, build, problem, failures } = last;
    this.#needs.log(problem ? 'WARN' : 'INFO', { code: 'update_ended', version, build, problem: problem ?? undefined, failures });
    if (problem && problem !== 'closed' && (failures >= TRIES || FOR_OWNER.includes(problem))) this.#needs.gaveUp(version, WHY[problem]);
  }

  /** Install now, if there is something and the moment is good. */
  consider() {
    if (!this.#offer || this.#installing || this.#closed) return;
    if (this.#cannot && (this.#cannot.why === 'cannot_move' || (this.#now() < this.#cannot.until && this.#wanted !== this.#offer.build))) return;
    // Without the server the new version would go back, which is no fault of its own.
    if (this.#wanted !== this.#offer.build && (this.#offer.asks || this.#away || this.#held() || this.#needs.inUse())) return;
    const work = this.#needs.work();
    if (work === 'run') this.#needs.makeWay();
    if (work !== 'none' || this.#looking) return;
    this.#install();
  }

  view(): UpdateView | undefined {
    if (this.#trial)
      return {
        state: 'installing', now: false, look: false, title: say('Checking whether the new version works'),
        text: say('It is done once the server is reached. If that takes more than a few minutes, or if you quit the app now, it goes back to the version before.'),
      };
    const offer = this.#offer;
    if (!offer) return this.#nothingNew();
    const lines = notesOf(offer);
    const notes = lines.length ? say(' New: {notes}', { notes: lines.join(', ') }) : '';
    const { version } = offer;
    const look = false;
    if (this.#installing || this.#wanted === offer.build) {
      const work = this.#installing ? 'none' : this.#needs.work();
      const text = { none: '', run: say('Collecting stops for a moment for the change. '), captions: say('It changes once the current caption is written. ') }[work];
      return { state: 'installing', version, title: say('Changing to version {version}', { version }), now: false, look, text: say('{before}The app closes for a moment and opens again by itself in about a minute.', { before: text }) };
    }
    const last = this.#failed();
    const cannot = this.#cannot;
    const why = cannot ? `${WHY[cannot.why]}${cannot.why === 'cannot_move' ? '' : say(' The current version works as before.')}` : last && say('{why} The current version works as before.', { why: WHY[last.problem ?? 'not_installed'] });
    if (why) {
      const next = cannot ? (cannot.why === 'cannot_move' ? '' : say(' It tries again in {time}.', { time: this.#unbegun > 1 ? say('a day') : say('an hour') })) : offer.asks ? say(' Press again to try once more.') : last && last.failures < TRIES ? say(' It tries again in {time}.', { time: rest(last) === DAY ? say('about a day') : say('about an hour') }) : say(' It no longer tries by itself.');
      return { state: 'failed', version, title: say('Could not change to version {version}', { version }), now: cannot?.why !== 'cannot_move', look, text: `${why}${next}` };
    }
    return { state: 'ready', version, title: say('Version {version} is here', { version }), now: true, look, text: say('{when} If it does not work well, it goes back to the current version by itself.{notes}', { when: offer.asks ? say('This version changes only when you press.') : say('It changes by itself while the computer is not used.'), notes }) };
  }

  #nothingNew(): UpdateView | undefined {
    if (this.#fetching)
      return { state: 'fetching', version: this.#fetching, title: say('Getting version {version}', { version: this.#fetching }), text: say('Everything continues meanwhile.'), now: false, look: false };
    if (!this.#needs.enrolled()) return undefined;
    if (this.#asked) return { state: 'unknown', title: say('Looking for a new version'), text: say('Everything continues.'), now: false, look: false };
    const look = !this.#looking;
    switch (this.#looked) {
      case 'latest':
        return { state: 'latest', title: say('This is the newest version'), text: say('When a new version is published, the server changes first within minutes, and the app changes by itself while the computer is not used.'), now: false, look };
      case 'coming':
        return { state: 'fetching', version: this.#coming ?? '', title: say('The server is preparing version {version}', { version: this.#coming ?? '' }), text: say('Once it is ready, the app gets it by itself. Everything continues.'), now: false, look };
      case 'off':
        return { state: 'unknown', title: say('This app does not update itself'), text: say('New versions have to be installed by hand.'), now: false, look: false };
      case 'failed':
        if (this.#trouble === 'no_space')
          return { state: 'unknown', title: say('The new version could not be fetched'), text: say('There is not enough free space on the disk. Once you free some, it is fetched within minutes.'), now: false, look };
        return { state: 'unknown', title: say('Could not look for a new version'), text: say('It looks again within minutes.'), now: false, look };
      case 'none': {
        const last = this.#last();
        // Until the first look nobody knows whether that version is still the one to have.
        // One before this version is over, and stands among the past ones only.
        if (last?.problem && last.problem !== 'closed' && last.build > this.#needs.build) {
          const { title, text } = ended(last);
          return { state: 'failed', title, text: say('{text} The current version works as before. It looks for a new version again soon.', { text }), now: false, look };
        }
        return { state: 'unknown', title: say('It looks for a new version soon'), text: say('It looks for the first time one minute after the app was opened.'), now: false, look };
      }
    }
  }

  #now() {
    return this.#needs.now?.() ?? Date.now();
  }
  #file(name: string) {
    return join(this.#folder, name);
  }
  #note(name: string, text: string) {
    note(this.#file(name), text);
  }
  #last(): Last | undefined {
    return read<Last>(this.#file('last.json'));
  }
  /** The last update to the offered release did not work. */
  #failed(): Last | undefined {
    const last = this.#last();
    // 0 stands for a package that could not even be read.
    const same = last && (last.build === this.#offer?.build || last.build === 0);
    return same && last.problem && last.problem !== 'closed' ? last : undefined;
  }
  /** Not again by itself for now. */
  #held() {
    const last = this.#failed();
    return !!last && (last.failures >= TRIES || this.#now() - Date.parse(last.at) < rest(last));
  }

  #start(flags: string[]): ChildProcess {
    // Written anew, so that marks of the system on the original do not come along.
    if (!flags.includes('--resume') || !existsSync(this.#helper)) {
      rmSync(this.#helper, { force: true });
      writeFileSync(this.#helper, readFileSync(this.#needs.engine), { mode: 0o700 });
      chmodSync(this.#helper, 0o700);
    }
    const log = openSync(this.#file('update.log'), flags.includes('--resume') ? 'a' : 'w', 0o600);
    try {
      const { app, data, build } = this.#needs;
      const helper = spawn(
        this.#helper,
        ['update-install', this.#folder, app, data, String(process.pid), String(build), ...flags],
        // Its own group and no window: it has to outlive the app.
        { cwd: this.#folder, detached: true, windowsHide: true, stdio: ['pipe', 'pipe', log] },
      );
      // It waits for the end of this program, so this program must not wait for it.
      helper.unref();
      (helper.stdin as Socket | null)?.unref();
      (helper.stdout as Socket | null)?.unref();
      return helper;
    } finally {
      closeSync(log);
    }
  }

  #install() {
    this.#installing = true;
    this.#needs.changed();
    const failed = (why: Problem, error?: unknown) => {
      if (error) console.error(error);
      this.#needs.log('WARN', { code: 'update_not_begun', version: this.#offer?.version, build: this.#offer?.build, problem: why });
      this.#installing = false;
      this.#wanted = undefined;
      this.#cannot = { why, until: this.#now() + rest({ failures: ++this.#unbegun }) };
      this.#needs.changed();
    };
    try {
      const pressed = this.#wanted === this.#offer?.build;
      const helper = this.#start((pressed ? this.#watched : this.#needs.visible() && !this.#needs.startsAway()) ? [] : ['--hidden']);
      this.#cannot = undefined;
      const refused = () => failed('cannot_move');
      helper.once('error', (error) => failed(reason(error), error));
      // It says why it cannot work in its own log, and that is only ever the place of the app.
      helper.once('exit', refused);
      // It is ready, and goes on when this program has ended.
      helper.stdout?.once('data', () => {
        helper.off('exit', refused);
        this.#unbegun = 0;
        this.#needs.log('INFO', { code: 'update_begins', version: this.#offer?.version, build: this.#offer?.build });
        if (pressed && this.#offer) this.#needs.leaves(this.#offer.version);
        this.#needs.quit();
      });
    } catch (error: unknown) {
      failed(reason(error), error);
    }
  }
}
