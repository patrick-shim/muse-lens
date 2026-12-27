// What the server knows of the whole library: how many photos wait for a caption, which
// photos are saved at all, and how fast is collected. What an earlier server does not know is
// not shown.
import type { CaptionCounts, PhotoChoice, PhotoChoiceState, Speed, SpeedState } from '../../../../server/generated/web-v1';
import { TRIALS } from '../../../../server/generated/situations';
import { LOWEST } from '../shared/line';
import { SPEEDS } from '../shared/presentation';
import type { Ask } from './directory';

/** Each question starts a program, so they are few. */
const EVERY = 60_000;
/** Another computer may have changed the speed. */
const SPEED_EVERY = 60_000;
/** At least this long between two, also when something changed. */
const SOONEST = 15_000;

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

export class Library {
  counts: CaptionCounts | undefined;
  choice: PhotoChoiceState | undefined;
  /** The choice on its way to the server. */
  choosing: PhotoChoice | undefined;
  speed: SpeedState | undefined;
  /** The speed on its way to the server. */
  speeding: Speed | undefined;
  #speedAt = 0;
  #speedAge = 0;
  #asked = 0;
  #asking = false;
  #age = 0;

  constructor(
    readonly ask: Ask,
    readonly changed: () => void,
    /** The owner chose a faster speed, here or on another computer. */
    readonly faster: () => Promise<void> = async () => {},
  ) {}

  /** Another server, or the same one renewed. */
  async begin() {
    this.#asked = 0;
    await Promise.all([this.look(), this.#readChoice(), this.#readSpeed()]);
  }

  /** Call often. It asks the server when it is time. */
  async look(news = false, now = Date.now()) {
    if (this.#asking || now - this.#asked < (news ? SOONEST : EVERY)) return;
    this.#asked = now;
    if (now - this.#speedAt >= SPEED_EVERY) void this.#readSpeed();
    this.#asking = true;
    try {
      const { status, body } = await this.ask({ method: 'GET', path: '/captions' });
      const counts = body as Partial<CaptionCounts> | undefined;
      if (status === 200 && number(counts?.waiting) && number(counts.written_today))
        this.counts = { waiting: counts.waiting, written_today: counts.written_today };
      else if (status === 404 && this.counts) this.counts = undefined;
      else return;
      this.changed();
    } finally {
      this.#asking = false;
    }
  }

  async #readChoice() {
    const age = ++this.#age;
    const { status, body } = await this.ask({ method: 'GET', path: '/photo-choice' });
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
    if (this.speeding || age !== this.#speedAge) return;
    const faster = status === 200 && this.#takeSpeed(body);
    if (status === 404 && this.speed) this.speed = undefined;
    else if (status !== 200) return;
    this.changed();
    if (faster) await this.faster();
  }

  /** Whether it is a faster one than before. */
  #takeSpeed(body: unknown) {
    const state = body as Partial<SpeedState> | undefined;
    if (!Array.isArray(state?.offers) || !Array.isArray(state.used) || !state.offers.some(({ speed }) => speed === state.speed)) return false;
    const before = this.speed?.speed;
    this.speed = state as SpeedState;
    const order = SPEEDS.map(({ value }) => value);
    return !!before && order.indexOf(this.speed.speed) > order.indexOf(before);
  }

  /** Why it was refused, in words for the owner, or nothing when it was done. */
  async chooseSpeed(speed: Speed): Promise<string | undefined> {
    // Another computer may have chosen since the last look, so it is sent in any case.
    if (this.speeding || !this.speed) return undefined;
    this.speeding = speed;
    let faster = false;
    this.#speedAge++;
    this.changed();
    try {
      const { status, body } = await this.ask({ method: 'PUT', path: '/speed', body: { speed } });
      if (status >= 200 && status < 300) {
        faster = this.#takeSpeed(body);
        return undefined;
      }
      if (status === 401 || status === 403) return `${TRIALS['app_refused']!.title}. ${TRIALS['app_refused']!.youCan}`;
      return '수집 속도를 바꾸지 못했습니다. 서버에 닿는지 확인하고 다시 골라 주세요.';
    } finally {
      this.speeding = undefined;
      this.changed();
      if (faster) await this.faster();
    }
  }

  /** Why it was refused, in words for the owner, or nothing when it was done. */
  async choose(choice: PhotoChoice, from?: number): Promise<string | undefined> {
    if (this.choosing || !this.choice) return undefined;
    if (this.choice.choice === choice && (from === undefined || from === this.choice.any_trace_from)) return undefined;
    const { person_from } = this.choice;
    if (from !== undefined && !(from >= LOWEST && from < person_from && Math.abs(from * 1000 - Math.round(from * 1000)) < 1e-6))
      return `기준은 ${LOWEST}부터 ${Math.round(person_from * 1000 - 1) / 1000}까지 0.001 단위로 정할 수 있습니다.`;
    this.choosing = choice;
    this.#age++;
    this.changed();
    try {
      const { status, body } = await this.ask({ method: 'PUT', path: '/photo-choice', body: { choice, ...(from === undefined ? {} : { any_trace_from: from }) } });
      if (status >= 200 && status < 300) {
        this.#take(body);
        return undefined;
      }
      void this.#readChoice();
      if (status === 409) return conflict(body);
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
