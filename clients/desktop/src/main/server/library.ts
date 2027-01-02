// What the server knows of the whole library: how many photos wait for a caption, which
// photos are saved at all, and how fast is collected.
import type { CaptionCounts, DayChange, HoursState, PhotoChoice, PhotoChoiceState, Speed, SpeedChange, SpeedState } from '../../../../../server/generated/web-v1';
import { REFUSALS, TRIALS } from '../../../../../ui/src/words/situations';
import { until } from '../../../../../ui/src/words/format';
import { LOWEST } from '../../shared/line';
import { isNight, onceNote, SPEEDS } from '../../shared/presentation';
import type { Command } from '../../shared/view';
import { failedHere } from './directory';
import { dayFull } from './day-full';
import type { AskServer } from './server-routes';
import { say } from '../../shared/words/say';

/** Each question starts a program, so they are few. */
const EVERY = 60_000;
/** Another computer may have changed the speed or the choice of photos. */
const SPEED_EVERY = 60_000;
/** At least this long between two, also when something changed. */
const SOONEST = 15_000;

const silent = () => `${REFUSALS['engine_silent']!.title}. ${REFUSALS['engine_silent']!.youCan}`;

const number = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value) && value >= 0;

/** Why the server keeps the choice it has. */
function conflict(body: unknown): string {
  const { message } = (body ?? {}) as { message?: unknown };
  const words = typeof message === 'string' ? message : '';
  const profile = /@([\w.]+)/.exec(words)?.[1];
  if (profile) return say('It could not be changed, as it does not fit the line set for the profile @{profile} alone. Check the settings of that profile on the server.', { profile });
  return say('The settings are being changed somewhere else, too. Choose again in a moment.');
}

/** Whether the owner changed the hours so that more may be collected now. When a rest ends as planned, the wait ends by itself. */
function sooner(before: HoursState, now: HoursState) {
  const opens = Date.parse(before.opens_at ?? '');
  const earlier = opens > Date.now() && !(Date.parse(now.opens_at ?? '') >= opens);
  const chosen = before.on !== now.on || JSON.stringify(before.windows) !== JSON.stringify(now.windows);
  const freer = (['free_until', 'day_free_until'] as const).some((until) => now[until] !== undefined && now[until] !== before[until]);
  return earlier || chosen || freer;
}

type PaceCommand = Extract<Command, { type: 'speed' | 'day-limit' | 'count-anew' | 'hours' | 'free' | 'begin-now' }>;

export class Library {
  #counts: CaptionCounts | undefined;
  /** The captions that this computer wrote so far, now and when the server last counted. Nothing before its program told it. */
  #written: number | undefined;
  #writtenThen = 0;
  /** Something changed since the server was asked. */
  #news = false;
  choice: PhotoChoiceState | undefined;
  /** The choice on its way to the server. */
  choosing: PhotoChoice | undefined;
  speed: SpeedState | undefined;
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
    /** The first answer is here, and there is none to compare it with. */
    readonly first: () => Promise<void> = async () => {},
  ) {}

  /** What the server counted, and what this computer wrote since. */
  get counts(): CaptionCounts | undefined {
    if (!this.#counts) return undefined;
    const { waiting, written_today } = this.#counts;
    const since = Math.max(0, (this.#written ?? 0) - this.#writtenThen);
    return { waiting: Math.max(0, waiting - since), written_today: written_today + since };
  }

  /** `total` is counted by the program that writes captions. */
  wrote(total: number) {
    if (total === this.#written) return;
    // The app has just started, and the server may have counted without these. Or the program was
    // set up anew, and counts from the start.
    if (this.#written === undefined || total < this.#written) this.#writtenThen = total;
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

  /** Call often. It asks the server when it is time, and also after the clock was put back. */
  async look(news = false, now = Date.now()) {
    if (news) this.#news = true;
    if (this.#asking || Math.abs(now - this.#asked) < (this.#news ? SOONEST : EVERY)) return;
    this.#asked = now;
    this.#news = false;
    const written = this.#written;
    if (Math.abs(now - this.#speedAt) >= SPEED_EVERY) {
      void this.#readSpeed();
      void this.#readChoice();
    }
    this.#asking = true;
    try {
      const { status, body } = await this.ask({ method: 'GET', path: '/captions' });
      const counts = body as Partial<CaptionCounts> | undefined;
      if (status === 200 && number(counts?.waiting) && number(counts.written_today)) {
        this.#counts = { waiting: counts.waiting, written_today: counts.written_today };
        this.#writtenThen = Math.min(written ?? this.#written ?? 0, this.#written ?? 0);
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
    const first = !this.speed;
    const faster = status === 200 && this.#takeSpeed(body);
    if (status === 404 && this.speed) this.speed = undefined;
    else if (status !== 200) return;
    this.changed();
    if (faster) await this.faster();
    else if (first && this.speed) await this.first();
  }

  /** Whether a wait for a limit may be over now: a faster speed, other hours, or developer mode. */
  #takeSpeed(body: unknown) {
    const state = body as Partial<SpeedState> | undefined;
    if (!Array.isArray(state?.offers) || !Array.isArray(state.used) || !state.offers.some(({ speed }) => speed === state.speed)) return false;
    const known = this.speed;
    const before = known?.speed;
    const hours = known?.hours;
    const counted = known?.counted;
    this.speed = state as SpeedState;
    const order = SPEEDS.map(({ value }) => value);
    const anew = this.speed.counted?.since;
    if (counted && anew && anew !== counted.since) return true;
    if (known && this.speed.developing && this.speed.developing.until !== known.developing?.until) return true;
    return (!!hours && sooner(hours, this.speed.hours)) || (!!before && order.indexOf(this.speed.speed) > order.indexOf(before));
  }

  chooseSpeed(speed: Speed) {
    return this.#changeSpeed({ speed }, say('The limit for a day'));
  }
  /** Leave the posts of 24 hours unlimited for a time. */
  chooseDay(day: DayChange) {
    return this.#changeSpeed({ day }, say('The limit for a day'));
  }
  /** The day begins at nothing. */
  countAnew() {
    return this.#changeSpeed({ count: 'anew' }, say('What was counted today'));
  }
  chooseHours(change: Pick<SpeedChange, 'hours' | 'free'>) {
    return this.#changeSpeed(change, say('The collecting hours'));
  }

  /** This computer begins its day. */
  beginNow() {
    return this.#changeSpeed({ begin_now: 'here' }, say('The beginning of the day'));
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
      if (failedHere(answer)) return silent();
      if (status === 401 || status === 403) return `${TRIALS['app_refused']!.title}. ${TRIALS['app_refused']!.youCan}`;
      if (status === 422 && change.day) return say('{what} could not be changed. Check that the time is within 24 hours from now.', { what });
      if (status === 422) return say('{what} could not be changed. Check that no times overlap, that none ends before it begins, and that the time without rest is not longer than 2 weeks.', { what });
      return say('{what} could not be changed. Check that the server is reached and choose again.', { what });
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
      return say('The line can be from {lowest} to {highest}, in steps of 0.001.', { lowest: LOWEST, highest: Math.round(person_from * 1000 - 1) / 1000 });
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
      if (failedHere(answer)) return silent();
      if (status === 401 || status === 403) return `${TRIALS['app_refused']!.title}. ${TRIALS['app_refused']!.youCan}`;
      if (from !== undefined && status >= 400 && status < 500)
        return say('The server did not accept this line. Set another value.');
      return say('The photos to collect could not be changed. Check that the server is reached and choose again.');
    } finally {
      this.choosing = undefined;
      this.changed();
    }
  }
}

/** Why this computer does not begin its day although the owner asked for it, or nothing. */
async function begins(library: Library): Promise<string | undefined> {
  const hours = library.speed?.hours;
  if (hours && isNight(hours, Date.now())) return say('Nothing is collected from 22:00 to 08:00, to protect your account. Press it from 08:00 on, and it begins at once.');
  const refused = await library.beginNow();
  if (refused) return refused;
  const opens = library.speed?.hours.opens_at;
  if (!opens) return undefined;
  return say('It waits for the collecting hours that you chose, and goes on at {when}. Change the hours to begin earlier.', { when: until(new Date(opens)) });
}

/** What the owner changes of the speed and its hours, and why not if the server refuses. */
export async function changePace(library: Library, command: PaceCommand): Promise<string | undefined> {
  const timed = (time: number) => ({ until: new Date(time).toISOString() });
  switch (command.type) {
    case 'speed':
      return library.chooseSpeed(command.speed);
    case 'day-limit':
      return library.chooseDay(command.until === 'end' ? 'end' : timed(command.until));
    case 'count-anew':
      return library.countAnew();
    case 'hours':
      return library.chooseHours({ hours: { on: command.on, ...(command.windows ? { windows: command.windows } : {}) } });
    case 'begin-now':
      return begins(library);
    case 'free': {
      // Only the hours would be set aside. With a day that is full nothing comes of it.
      const day = command.until === 'once' && dayFull(library.speed);
      if (day) return onceNote(day, Date.parse(library.speed!.posts_from!));
      return library.chooseHours({ free: (typeof command.until === 'number' ? timed(command.until) : command.until) || 'end' });
    }
  }
}
