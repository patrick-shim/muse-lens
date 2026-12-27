// The updates of this app. It asks the engine now and then whether the server has a newer
// release, and lets a copy of the engine replace the app at a moment that disturbs nobody.
// What a release is, whether it is genuine and the replacing itself is all in the engine.
import { type ChildProcess, execFile, spawn } from 'node:child_process';
import { chmodSync, closeSync, existsSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import type { Socket } from 'node:net';
import { join } from 'node:path';
import type { UpdateView } from '../shared/view';

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
const LOOK_EVERY = 10 * MINUTE;
const TRIES = 3;

type Look = 'none' | 'latest' | 'off' | 'failed';
/** `asks`: the system will ask the owner something afterwards, so the owner has to be there. */
type Offer = { build: number; version: string; notes: string[]; asks: boolean };
type Problem =
  | 'not_genuine' | 'no_space' | 'not_allowed' | 'not_installed' | 'did_not_start' | 'no_server' | 'closed' | 'cannot_move';
/** How the last update ended, written by the engine. */
export type Last = { build: number; version: string; problem: Problem | null; at: string; failures: number };

const WHY: Record<Problem, string> = {
  not_genuine: '받은 파일이 게시된 것과 달랐습니다.',
  no_space: '디스크에 빈 공간이 모자랐습니다.',
  not_allowed: '컴퓨터가 앱을 바꾸는 것을 막았습니다. Mac에서는 시스템 설정의 개인정보 보호 및 보안에서 앱 관리를 허용해 주세요.',
  not_installed: '새 버전을 설치하지 못했습니다.',
  did_not_start: '새 버전이 열리지 않았습니다.',
  no_server: '새 버전이 서버에 닿지 못했습니다.',
  closed: '확인이 끝나기 전에 새 버전이 닫혔습니다.',
  cannot_move: '앱이 응용 프로그램 폴더에 있어야 스스로 바꿀 수 있습니다.',
};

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
  /** A version is here that only the owner's click installs. */
  asks(version: string): void;
  quit(): void;
  changed(): void;
  now?(): number;
};

type Answer = { state?: string; problem?: string } & Partial<Offer>;
function parsed(line: string | undefined): Answer | undefined {
  try {
    return JSON.parse(line ?? '') as Answer;
  } catch {
    return undefined;
  }
}

function read<T>(path: string): T | undefined {
  try {
    return JSON.parse(readFileSync(path, 'utf8')) as T;
  } catch {
    return undefined;
  }
}

export class Updater {
  readonly #needs: Needs;
  readonly #folder: string;
  readonly #helper: string;
  #offer: Offer | undefined;
  #cannotMove = false;
  /** The build that the owner clicked. The click counts for no other one. */
  #wanted: number | undefined;
  #installing = false;
  #closed = false;
  #nextLook = 0;
  /** What the last look said. */
  #looked: Look = 'none';
  /** The release whose bytes are on their way. */
  #fetching: string | undefined;
  #looking: ChildProcess | undefined;
  #timer: ReturnType<typeof setInterval> | undefined;
  /** This start is the trial of a new version, until the server answered. */
  #trial = false;

  constructor(needs: Needs) {
    this.#needs = needs;
    this.#folder = `${needs.data}-updates`;
    this.#helper = join(this.#folder, process.platform === 'win32' ? 'muselens-update.exe' : 'muselens-update');
  }

  /** As early as possible, or a new version counts as one that does not start. */
  begin() {
    if (!existsSync(this.#file('trial.json'))) return;
    this.#trial = read<{ build: number }>(this.#file('trial.json'))?.build === this.#needs.build;
    this.#note('running', String(process.pid));
    // After a power cut nobody else decides about the trial. Otherwise this ends at once.
    this.#start(['--resume']).on('error', console.error);
  }

  start(every = MINUTE / 2, first = MINUTE) {
    this.#nextLook = this.#now() + first;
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
    this.consider();
  }

  tick() {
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
      this.#needs.changed();
    });
  }

  /** What the engine found. A failed look changes nothing, the next one comes soon. */
  answered(output: string | undefined) {
    // The last line counts. One before it tells of a release that is being fetched.
    const answer = parsed(output?.trim().split('\n').at(-1)) ?? {};
    this.#looked = answer.state === 'none' ? 'latest' : answer.state === 'off' ? 'off' : 'failed';
    if (answer.state === 'ready' && answer.build && answer.version)
      this.#offer = { build: answer.build, version: answer.version, notes: answer.notes ?? [], asks: !!answer.asks };
    else if (answer.state === 'none' || answer.state === 'off') this.#offer = undefined;
    else {
      console.error('No answer about updates', output);
      // The same file would be fetched again and again.
      if (answer.problem === 'not_genuine') this.#nextLook = this.#now() + 6 * 60 * MINUTE;
    }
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

  /** Install now, if there is something and the moment is good. */
  consider() {
    if (!this.#offer || this.#installing || this.#closed || this.#cannotMove) return;
    if (this.#wanted !== this.#offer.build && (this.#offer.asks || this.#held() || this.#needs.inUse())) return;
    const work = this.#needs.work();
    if (work === 'run') this.#needs.makeWay();
    if (work !== 'none' || this.#looking) return;
    this.#install();
  }

  view(): UpdateView | undefined {
    const offer = this.#offer;
    if (!offer) return this.#nothingNew();
    const notes = offer.notes.length ? ` 바뀐 점: ${offer.notes.join(', ')}` : '';
    const { version } = offer;
    if (this.#installing || this.#wanted === offer.build)
      return { state: 'installing', version, title: `${version} 버전으로 바꾸는 중입니다`, now: false, text: '끝나면 앱이 저절로 다시 열립니다.' };
    const last = this.#failed();
    const why = this.#cannotMove ? WHY.cannot_move : last && `${WHY[last.problem ?? 'not_installed']} 지금 버전은 그대로 잘 동작합니다.`;
    if (why) {
      const next = this.#cannotMove ? '' : offer.asks ? ' 다시 누르시면 한 번 더 해 봅니다.' : last && last.failures < TRIES ? ' 하루쯤 뒤에 다시 해 봅니다.' : ' 더는 스스로 해 보지 않습니다.';
      return { state: 'failed', version, title: `${version} 버전으로 바꾸지 못했습니다`, now: !this.#cannotMove, text: `${why}${next}` };
    }
    return { state: 'ready', version, title: `${version} 버전이 나왔습니다`, now: true, text: `${offer.asks ? '이번 버전은 누르셔야 바뀝니다.' : '컴퓨터를 쓰지 않을 때 스스로 바꿉니다.'}${notes}` };
  }

  #nothingNew(): UpdateView | undefined {
    if (this.#fetching)
      return { state: 'fetching', version: this.#fetching, title: `${this.#fetching} 버전을 받는 중입니다`, text: '받는 동안에도 하던 일은 계속합니다.', now: false };
    if (!this.#needs.enrolled()) return undefined;
    switch (this.#looked) {
      case 'latest':
        return { state: 'latest', title: '최신 버전입니다', text: '새 버전이 나오면 컴퓨터를 쓰지 않을 때 저절로 바뀝니다.', now: false };
      case 'off':
        return { state: 'unknown', title: '스스로 바뀌지 않는 앱입니다', text: '새 버전은 직접 설치해야 합니다.', now: false };
      case 'failed':
        return { state: 'unknown', title: '새 버전을 확인하지 못했습니다', text: '10분 안에 다시 확인합니다.', now: false };
      case 'none':
        return { state: 'unknown', title: '새 버전이 있는지 곧 확인합니다', text: '앱을 켜고 1분 뒤에 처음 확인합니다.', now: false };
    }
  }

  #now() {
    return this.#needs.now?.() ?? Date.now();
  }
  #file(name: string) {
    return join(this.#folder, name);
  }
  #note(name: string, text: string) {
    try {
      const partial = this.#file(`${name}.partial`);
      writeFileSync(partial, text);
      renameSync(partial, this.#file(name));
    } catch (error: unknown) {
      console.error(error);
    }
  }
  /** The last update to the offered release did not work. */
  #failed(): Last | undefined {
    const last = read<Last>(this.#file('last.json'));
    // 0 stands for a package that could not even be read.
    const same = last && (last.build === this.#offer?.build || last.build === 0);
    return same && last.problem && last.problem !== 'closed' ? last : undefined;
  }
  /** Not again by itself for now. */
  #held() {
    const last = this.#failed();
    return !!last && (last.failures >= TRIES || this.#now() - Date.parse(last.at) < DAY);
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
    const failed = (error: unknown) => {
      console.error(error);
      this.#installing = false;
      this.#wanted = undefined;
      this.#cannotMove = true;
      this.#needs.changed();
    };
    try {
      const helper = this.#start(this.#needs.visible() ? [] : ['--hidden']);
      helper.once('error', failed);
      helper.once('exit', failed);
      // It is ready, and goes on when this program has ended.
      helper.stdout?.once('data', () => {
        helper.off('exit', failed);
        this.#needs.quit();
      });
    } catch (error: unknown) {
      failed(error);
    }
  }
}
