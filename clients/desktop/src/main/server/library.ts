// What the server knows of the whole library: how many photos wait for a caption, which
// photos are saved at all, and how fast is collected. What an earlier server does not know is
// not shown.
import type { CaptionCounts, DayChange, HoursState, PhotoChoice, PhotoChoiceState, Speed, SpeedChange, SpeedState } from '../../../../../server/generated/web-v1';
import { REFUSALS, TRIALS } from '../../../../../server/generated/situations';
import { LOWEST } from '../../shared/line';
import { onceNote, SPEEDS } from '../../shared/presentation';
import type { Command } from '../../shared/view';
import { failedHere } from './directory';
import { dayFull } from './day-full';
import type { AskServer } from './server-routes';

/** Each question starts a program, so they are few. */
const EVERY = 60_000;
/** Another computer may have changed the speed or the choice of photos. */
const SPEED_EVERY = 60_000;
/** At least this long between two, also when something changed. */
const SOONEST = 15_000;

const FAILED = `${REFUSALS['engine_silent']!.title}. ${REFUSALS['engine_silent']!.youCan}`;

const number = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value) && value >= 0;

/** Why the server keeps the choice it has. */
function conflict(body: unknown): string {
  const { message } = (body ?? {}) as { message?: unknown };
  const words = typeof message === 'string' ? message : '';
  // A server before 0.00.13.
  if (words.startsWith('Active work')) return '서버가 이전 버전이라 사진을 받는 중에는 바꿀 수 없습니다. 끝나거나 멈춘 뒤 다시 골라 주세요.';
  const profile = /@([\w.]+)/.exec(words)?.[1];
  if (profile) return `@${profile} 프로필에 따로 정해 둔 기준과 맞지 않아 바꾸지 못했습니다. 서버에서 그 프로필의 설정을 확인해 주세요.`;
  return '다른 곳에서 설정을 함께 바꾸고 있습니다. 잠시 뒤 다시 골라 주세요.';
}

/** Whether the owner changed the hours so that more may be collected now. When a rest ends as planned, the wait ends by itself. */
function sooner(before: HoursState, now: HoursState) {
  const opens = Date.parse(before.opens_at ?? '');
  const earlier = opens > Date.now() && !(Date.parse(now.opens_at ?? '') >= opens);
  const chosen = before.on !== now.on || JSON.stringify(before.windows) !== JSON.stringify(now.windows);
  const freer = (['free_until', 'day_free_until'] as const).some((until) => now[until] !== undefined && now[until] !== before[until]);
  return earlier || chosen || freer;
}

/** An earlier server knows no hours. */
type KnownSpeed = Omit<SpeedState, 'hours'> & Partial<Pick<SpeedState, 'hours'>>;

type PaceCommand = Extract<Command, { type: 'speed' | 'day-limit' | 'count-anew' | 'hours' | 'free' }>;

export class Library {
  #counts: CaptionCounts | undefined;
  /** The captions that this computer wrote so far, now and when the server last counted. */
  #written = 0;
  #writtenThen = 0;
  /** Something changed since the server was asked. */
  #news = false;
  choice: PhotoChoiceState | undefined;
  /** The choice on its way to the server. */
  choosing: PhotoChoice | undefined;
  speed: KnownSpeed | undefined;
  /** The speed on its way to the server. */
  speeding: Speed | undefined;
  /** What the server knows no answer to, as it is from before that. */
  readonly #unknown = new Set<'choice' | 'speed'>();
  #speedAt = 0;
  #speedAge = 0;
  #asked = 0;
  #asking = false;
  #age = 0;

  constructor(
    readonly ask: AskServer,
    readonly changed: () => void,
    /** The owner chose a faster speed, here or on another computer. */
    readonly faster: () => Promise<void> = async () => {},
  ) {}

  /** What the server counted, and what this computer wrote since. */
  get counts(): CaptionCounts | undefined {
    if (!this.#counts) return undefined;
    const { waiting, written_today } = this.#counts;
    const since = Math.max(0, this.#written - this.#writtenThen);
    return { waiting: Math.max(0, waiting - since), written_today: written_today + since };
  }

  /** `total` is counted by the program that writes captions. */
  wrote(total: number) {
    if (total === this.#written) return;
    // It was set up anew, and counts from the start.
    if (total < this.#written) this.#writtenThen = total;
    this.#written = total;
    this.#news = true;
  }

  get behind() {
    return this.#unknown.size > 0;
  }
  #knows(what: 'choice' | 'speed', status: number) {
    if (status === 404) this.#unknown.add(what);
    else if (status === 200) this.#unknown.delete(what);
  }

  /** Another server, or the same one renewed. */
  async begin() {
    this.#asked = 0;
    await Promise.all([this.#readChoice(), this.#readSpeed(), this.look()]);
  }

  /** A wait began. The hours it may come from are read at the next look. */
  speedAgain() {
    this.#speedAt = 0;
    this.#asked = 0;
  }

  /** Call often. It asks the server when it is time. */
  async look(news = false, now = Date.now()) {
    if (news) this.#news = true;
    if (this.#asking || now - this.#asked < (this.#news ? SOONEST : EVERY)) return;
    this.#asked = now;
    this.#news = false;
    const written = this.#written;
    if (now - this.#speedAt >= SPEED_EVERY) {
      void this.#readSpeed();
      void this.#readChoice();
    }
    this.#asking = true;
    try {
      const { status, body } = await this.ask({ method: 'GET', path: '/captions' });
      const counts = body as Partial<CaptionCounts> | undefined;
      if (status === 200 && number(counts?.waiting) && number(counts.written_today)) {
        this.#counts = { waiting: counts.waiting, written_today: counts.written_today };
        this.#writtenThen = Math.min(written, this.#written);
      } else if (status === 404 && this.#counts) this.#counts = undefined;
      else return;
      this.changed();
    } finally {
      this.#asking = false;
    }
  }

  async #readChoice() {
    const age = ++this.#age;
    const { status, body } = await this.ask({ method: 'GET', path: '/photo-choice' });
    this.#knows('choice', status);
    // The owner chose meanwhile, or it is asked again.
    if (this.choosing || age !== this.#age) return;
    if (status === 200) this.#take(body);
    else if (status === 404 && this.choice) this.choice = undefined;
    else return;
    this.changed();
  }

  #take(body: unknown) {
    const state = body as Partial<PhotoChoiceState> | undefined;
    if ((state?.choice === 'any_trace' || state?.choice === 'person') && number(state.any_trace_from) && number(state.person_from))
      this.choice = { choice: state.choice, any_trace_from: state.any_trace_from, person_from: state.person_from };
  }

  async #readSpeed() {
    this.#speedAt = Date.now();
    const age = ++this.#speedAge;
    const { status, body } = await this.ask({ method: 'GET', path: '/speed' });
    this.#knows('speed', status);
    if (this.speeding || age !== this.#speedAge) return;
    const faster = status === 200 && this.#takeSpeed(body);
    if (status === 404 && this.speed) this.speed = undefined;
    else if (status !== 200) return;
    this.changed();
    if (faster) await this.faster();
  }

  /** Whether a wait for a limit may be over now: a faster speed, or other hours. */
  #takeSpeed(body: unknown) {
    const state = body as Partial<SpeedState> | undefined;
    if (!Array.isArray(state?.offers) || !Array.isArray(state.used) || !state.offers.some(({ speed }) => speed === state.speed)) return false;
    const before = this.speed?.speed;
    const hours = this.speed?.hours;
    const counted = this.speed?.counted;
    this.speed = state as SpeedState;
    const order = SPEEDS.map(({ value }) => value);
    const anew = this.speed.counted?.since;
    if (counted && anew && anew !== counted.since) return true;
    return (!!hours && !!this.speed.hours && sooner(hours, this.speed.hours)) || (!!before && order.indexOf(this.speed.speed) > order.indexOf(before));
  }

  chooseSpeed(speed: Speed) {
    return this.#changeSpeed({ speed }, '하루 한도를');
  }
  /** Leave the posts of 24 hours unlimited for a time. */
  chooseDay(day: DayChange) {
    return this.speed?.hours ? this.#changeSpeed({ day }, '하루 한도를') : Promise.resolve('서버가 이전 버전이라 하루 한도를 바꿀 수 없습니다. 서버를 업데이트한 뒤 다시 해 주세요.');
  }
  /** The day begins at nothing. A server that does not tell what it counts knows no such request. */
  countAnew() {
    return this.speed?.counted ? this.#changeSpeed({ count: 'anew' }, '오늘 센 수를') : Promise.resolve('서버가 이전 버전이라 오늘 센 수를 처음부터 셀 수 없습니다. 서버를 업데이트한 뒤 다시 해 주세요.');
  }
  chooseHours(change: Pick<SpeedChange, 'hours' | 'free'>) {
    return this.speed?.hours ? this.#changeSpeed(change, '받는 시간을') : Promise.resolve('서버가 이전 버전이라 받는 시간을 정할 수 없습니다. 서버를 업데이트한 뒤 다시 해 주세요.');
  }

  /** Why it was refused, in words for the owner, or nothing when it was done. */
  async #changeSpeed(change: SpeedChange, what: string): Promise<string | undefined> {
    // Another computer may have chosen since the last look, so it is sent in any case.
    if (this.speeding || !this.speed) return undefined;
    this.speeding = change.speed ?? this.speed.speed;
    let faster = false;
    this.#speedAge++;
    this.changed();
    try {
      const answer = await this.ask({ method: 'PUT', path: '/speed', body: { ...change } });
      const { status, body } = answer;
      if (status >= 200 && status < 300) {
        faster = this.#takeSpeed(body);
        return undefined;
      }
      if (failedHere(answer)) return FAILED;
      if (status === 401 || status === 403) return `${TRIALS['app_refused']!.title}. ${TRIALS['app_refused']!.youCan}`;
      if (status === 422 && change.day) return `${what} 바꾸지 못했습니다. 지금부터 24시간 안의 때인지, 서버가 최신 버전인지 확인해 주세요.`;
      if (status === 422) return `${what} 바꾸지 못했습니다. 시간이 겹치거나 끝이 시작보다 빠르지 않은지, 쉬지 않는 기간이 2주를 넘지 않는지 확인해 주세요.`;
      return `${what} 바꾸지 못했습니다. 서버에 닿는지 확인하고 다시 골라 주세요.`;
    } finally {
      this.speeding = undefined;
      this.changed();
      if (faster) await this.faster();
    }
  }

  /** Why it was refused, in words for the owner, or nothing when it was done. */
  async choose(choice: PhotoChoice, from?: number): Promise<string | undefined> {
    if (this.choosing || !this.choice) return undefined;
    // Another computer may have chosen since the last look, so it is sent in any case.
    const { person_from } = this.choice;
    if (from !== undefined && !(from >= LOWEST && from < person_from && Math.abs(from * 1000 - Math.round(from * 1000)) < 1e-6))
      return `기준은 ${LOWEST}부터 ${Math.round(person_from * 1000 - 1) / 1000}까지 0.001 단위로 정할 수 있습니다.`;
    this.choosing = choice;
    this.#age++;
    this.changed();
    try {
      const answer = await this.ask({ method: 'PUT', path: '/photo-choice', body: { choice, ...(from === undefined ? {} : { any_trace_from: from }) } });
      const { status, body } = answer;
      if (status >= 200 && status < 300) {
        this.#take(body);
        return undefined;
      }
      void this.#readChoice();
      if (status === 409) return conflict(body);
      if (failedHere(answer)) return FAILED;
      if (status === 401 || status === 403) return `${TRIALS['app_refused']!.title}. ${TRIALS['app_refused']!.youCan}`;
      // A server from before the line could be moved knows no such request.
      if (from !== undefined && status >= 400 && status < 500)
        return '서버가 이 기준을 받아들이지 않았습니다. 서버가 이전 버전이면 업데이트한 뒤 다시 정해 주세요.';
      return '받을 사진을 바꾸지 못했습니다. 서버에 닿는지 확인하고 다시 골라 주세요.';
    } finally {
      this.choosing = undefined;
      this.changed();
    }
  }
}

/** What the owner changes of the speed and its hours, and why not if the server refuses. */
export async function changePace(library: Library, command: PaceCommand): Promise<string | undefined> {
  const until = (time: number) => ({ until: new Date(time).toISOString() });
  switch (command.type) {
    case 'speed':
      return library.chooseSpeed(command.speed);
    case 'day-limit':
      return library.chooseDay(command.until === 'end' ? 'end' : until(command.until));
    case 'count-anew':
      return library.countAnew();
    case 'hours':
      return library.chooseHours({ hours: { on: command.on, ...(command.windows ? { windows: command.windows } : {}) } });
    case 'free': {
      // Only the hours would be set aside. With a day that is full nothing comes of it.
      const day = command.until === 'once' && dayFull(library.speed);
      if (day) return onceNote(day, Date.parse(library.speed!.posts_from!));
      return library.chooseHours({ free: (typeof command.until === 'number' ? until(command.until) : command.until) || 'end' });
    }
  }
}
