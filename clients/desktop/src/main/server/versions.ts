// Which version answers on the server.
import { isDeepStrictEqual } from 'node:util';
import { ticks } from '../../host/base/ticks';
import type { Feature, ProfileAnswer } from '../../shared/view';

/** How often a connected server is asked. */
const EVERY = 60_000;

/** What a side speaks, and the oldest of the other side that it still understands: `VERSIONS.md`. */
export type Contract = { number: number; accepts_from: number };
/** A program from before the number was told. */
const FIRST: Contract = { number: 1, accepts_from: 1 };
const counts = (value: unknown): value is number => Number.isInteger(value) && (value as number) > 0;
function told(value: unknown): Contract {
  const { number, accepts_from } = (value ?? {}) as Partial<Contract>;
  return counts(number) && counts(accepts_from) ? { number, accepts_from } : FIRST;
}
/** Who has to be updated before the two can collect together. The same rule as `behind` in `core/src/base/contract.rs`. */
export function apart(app: Contract, server: Contract): 'update_required' | 'server_too_old' | undefined {
  if (app.number < server.accepts_from) return 'update_required';
  return server.number < app.accepts_from ? 'server_too_old' : undefined;
}

const small = (value: unknown): value is number => Number.isInteger(value) && Number(value) > 0 && Number(value) < 65536;
export type Versions = { serverVersion?: string; serverBuild?: number; serverMade?: number; databaseVersion?: number; contract?: Contract; can?: readonly Feature[] };
/** Asks the server of this computer through the engine: only that talks to a server. */
export type AskVersion = () => Promise<ProfileAnswer>;
/** What an answer tells. Nothing if the server is not ready or is none of ours. */
function versionsOf({ status, body }: ProfileAnswer): Versions | undefined {
  if (status !== 200 || !body) return undefined;
  const { version, build, made, database, contract, can } = body as { version?: unknown; build?: unknown; made?: unknown; database?: unknown; contract?: unknown; can?: unknown };
  const at = typeof made === 'string' ? Date.parse(made) : NaN;
  return {
    contract: told(contract),
    // A server before 0.00.70 does not tell it, and can do none of them.
    can: Array.isArray(can) ? can.filter((one): one is Feature => typeof one === 'string') : [],
    ...(typeof version === 'string' && /^\d{1,4}(\.\d{1,4}){2}$/.test(version) ? { serverVersion: version } : {}),
    ...(small(build) ? { serverBuild: build } : {}),
    // A server before 0.00.25 does not tell when it was made.
    ...(Number.isNaN(at) ? {} : { serverMade: at }),
    // A server before 0.00.15 does not tell it.
    ...(small(database) ? { databaseVersion: database } : {}),
  };
}

/** The server can be replaced without the connection ever being seen to break, so it is asked again and again. */
export class ServerVersions {
  now: Versions = {};
  #asked = 0;
  /** Only the last question counts: an earlier one may have gone to another server. */
  #turn = 0;

  constructor(
    readonly ask: AskVersion,
    readonly changed: () => void,
  ) {}

  /** Another server, or the same one renewed. */
  begin() {
    this.now = {};
    this.#ask();
  }
  /** It may have been renewed: the next look asks. What it said last stays until it answers. */
  again() {
    this.#asked = -Infinity;
  }
  /** Call often. Whether it was time to ask. */
  look() {
    if (ticks.now() - this.#asked < EVERY) return false;
    this.#ask();
    return true;
  }
  #ask() {
    const turn = ++this.#turn;
    this.#asked = ticks.now();
    void this.ask().then((answer) => {
      const versions = versionsOf(answer);
      // One that just starts again. What it said last stays until it answers.
      if (!versions || turn !== this.#turn || isDeepStrictEqual(versions, this.now)) return;
      this.now = versions;
      this.changed();
    });
  }
}
