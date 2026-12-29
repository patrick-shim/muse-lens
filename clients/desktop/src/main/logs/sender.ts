// Brings the waiting lines to the server, one request at a time and in a program of its own, so
// the work neither waits for it nor ends with it. Without an answer it asks less and less often.
import type { AskServer } from '../server/server-routes';
import type { Batch, Outbox } from './outbox';

const EVERY = 30_000;
/** Between two requests while much is waiting, so that they never crowd out the work. */
const NEXT = 1_000;
const LONGEST = 10 * 60_000;
/** A server from before it took lines. It may be renewed at any time. */
const OLD_SERVER = 30 * 60_000;

export type Sending = 'waiting' | 'sent' | 'no_answer' | 'busy' | 'old_server';

export class Sender {
  state: Sending = 'waiting';
  /** Lines that the server read and did not take since the app started. They are not sent again. */
  refused = 0;
  /** What this server took last is known to be in the central log. */
  #central = false;
  #failures = 0;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #closed = false;

  constructor(
    readonly outbox: Pick<Outbox, 'next' | 'sent' | 'refused' | 'later'>,
    readonly ask: AskServer,
    /** The owner may want nothing to be sent. What waits already stays until then. */
    readonly on: () => boolean = () => true,
  ) {}

  /** Not before the server says it, and no longer once something goes wrong on the way. */
  get arrives() {
    return this.state === 'sent' && this.#central;
  }

  start() {
    this.#after(EVERY);
  }
  close() {
    this.#closed = true;
    clearTimeout(this.#timer);
  }

  /** Sends one request at most, and says how long to wait before the next one. */
  async once(): Promise<number> {
    if (!this.on()) return EVERY;
    const batch = await this.outbox.next();
    if (!batch) return EVERY;
    try {
      return await this.#send(batch);
    } catch {
      this.outbox.later();
      return this.#less('no_answer');
    }
  }

  async #send(batch: Batch): Promise<number> {
    const { status, body } = await this.ask({ method: 'POST', path: '/logs', body: { lines: batch.lines, dropped: batch.dropped } });
    // Something between here and the server may also answer with 200.
    if (status === 200 && typeof (body as { accepted?: unknown } | null | undefined)?.accepted === 'number') {
      await this.outbox.sent(batch);
      this.#failures = 0;
      this.state = 'sent';
      const { arrives, refused } = body as { arrives?: unknown; refused?: unknown };
      const now = typeof refused === 'number' ? refused : 0;
      this.refused += now;
      // While it refuses some, this computer keeps all of them itself.
      this.#central = arrives === true && !now;
      return batch.more ? NEXT : EVERY;
    }
    // The same request would get the same answer.
    if (status === 400 || status === 413 || status === 422) {
      await this.outbox.refused(batch);
      return this.#less('busy');
    }
    this.outbox.later();
    if (status === 404) {
      this.state = 'old_server';
      return OLD_SERVER;
    }
    return this.#less(status === 429 || status === 503 ? 'busy' : 'no_answer');
  }

  #less(state: Sending) {
    this.state = state;
    return Math.min(LONGEST, EVERY * 2 ** this.#failures++);
  }

  #after(wait: number) {
    if (this.#closed) return;
    this.#timer = setTimeout(() => void this.once().then((next) => this.#after(next)), wait).unref();
  }
}
