// How the server does, asked now and then. When it gives no answer, that is one, too: whether
// the server is away or only its database decides what the owner looks after.
import { ticks } from '../../host/base/ticks';
import type { PartHealth, ServerHealth } from '../../../../../server/generated/web-v1';
import { SITUATIONS } from '../../../../../ui/src/words/situations';
import type { HealthView } from '../../shared/view';
import { failedHere } from './directory';
import type { AskServer } from './server-routes';
import { say } from '../../shared/words/say';

/** Each question starts a program. One that was away is looked for sooner. */
const EVERY = 60_000;
const SOONER = 15_000;

const TONES: readonly unknown[] = ['ok', 'warn', 'bad'] satisfies PartHealth['tone'][];
const isPart = (value: unknown): value is PartHealth => {
  const { part, tone, text } = (value ?? {}) as Partial<PartHealth>;
  return typeof part === 'string' && TONES.includes(tone) && typeof text === 'string';
};

export class Health {
  view: HealthView | undefined;
  /** The server is from before it told this. */
  behind = false;
  #asked = 0;
  #well: number | undefined;
  #asking = false;
  /** Only an answer to the present server counts. */
  #turn = 0;

  constructor(
    readonly ask: AskServer,
    readonly changed: () => void,
    /** It was away and is there again, maybe as another version. */
    readonly back: () => void = () => undefined,
  ) {}

  /** Another server, or one that is there again. */
  again() {
    this.#turn += 1;
    this.#asked = 0;
    this.#asking = false;
  }

  /** When the server answered last that nothing keeps it from its work. */
  get well() {
    return this.view && !this.view.trouble ? this.#well : undefined;
  }

  /** Call often. It asks the server when it is time. */
  async look(now = ticks.now()) {
    if (this.#asking || now - this.#asked < (this.view?.trouble ? SOONER : EVERY)) return;
    this.#asked = now;
    this.#asking = true;
    const turn = this.#turn;
    const answer = await this.ask({ method: 'GET', path: '/health' }).catch((error: unknown) => {
      console.error(error);
      return { status: 0, body: { code: 'engine_silent' } };
    });
    if (turn !== this.#turn) return;
    this.#asking = false;
    const view = this.#read(answer);
    const { behind } = this;
    if (view || answer.status === 404) this.behind = !view;
    if (behind === this.behind && JSON.stringify(view) === JSON.stringify(this.view)) return;
    const back = this.view?.trouble && view && !view.trouble;
    this.view = view;
    if (back) this.back();
    this.changed();
  }

  #read(answer: Awaited<ReturnType<AskServer>>): HealthView | undefined {
    const { status, body } = answer;
    if (status === 200) {
      const { parts, problems } = (body ?? {}) as Partial<ServerHealth>;
      // A part that only a newer server has is still told with the words of that server.
      if (!Array.isArray(parts) || !Array.isArray(problems)) return undefined;
      this.#well = ticks.now();
      return { at: Date.now(), parts: parts.filter(isPart), problems };
    }
    const at = this.view?.at === undefined ? {} : { at: this.view.at };
    const without = (trouble: NonNullable<HealthView['trouble']>, part: PartHealth['part'], ...parts: PartHealth[]): HealthView => {
      const { tone, title } = SITUATIONS[trouble];
      return { ...at, trouble, parts: [...parts, { part, tone, text: title }], problems: [] };
    };
    if (failedHere(answer)) return { ...at, trouble: 'engine_silent', parts: [], problems: [] };
    if (status === 503)
      return (body as { code?: unknown } | undefined)?.code === 'database_unavailable'
        ? without('database_away', 'database', { part: 'server', tone: 'ok', text: say('It is on') })
        : without('server_starting', 'server');
    if (status === 0 || status === 502 || status === 504) return without('server_away', 'server');
    // A server from before this, or one that does not know this computer.
    return undefined;
  }
}
