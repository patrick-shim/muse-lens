// The profiles of the server as this app knows them. The whole list is held here, so a
// search answers at once however many there are. A change goes to the server, and the next
// answer comes from a list read after it.
import { execFile } from 'node:child_process';
import { plainName } from '../../../../../ui/src/words/computer-names';
import { ticks } from '../../host/base/ticks';
import type { Profile, ProfilePage } from '../../../../../server/generated/web-v1';
import type { ProfileAnswer, ProfileRequest } from '../../shared/view';

const ROOT = '/api/v1/profiles';
/** Longest use of a list without asking the server again. */
const FRESH = 15_000;
const PAGE = 100;
/** More pages than this are no list of a person. */
const MOST_PAGES = 100;

export type Ask = (request: ProfileRequest) => Promise<ProfileAnswer>;

/** No answer because of this app itself. It says nothing about the server. */
const FAILED = 'engine_silent';
export const failedHere = ({ status, body }: ProfileAnswer) =>
  status === 0 && (body as { code?: unknown } | null | undefined)?.code === FAILED;

/** Asks through the engine, which alone holds the key of this computer. */
export const askThrough =
  (engine: string, enrolled: () => string | null, root = ROOT): Ask =>
  (request) => {
    const bootstrap = enrolled();
    if (!bootstrap) return Promise.resolve({ status: 401, body: { code: 'app_not_connected' } });
    return new Promise((resolve) => {
      const child = execFile(
        engine,
        ['--profile-request'],
        { windowsHide: true, maxBuffer: 4 * 1024 * 1024, timeout: 30_000 },
        (error, output) => {
          try {
            if (error) throw error;
            const { status, body } = JSON.parse(output) as { status: number; body: unknown };
            resolve({ status, body });
          } catch (problem: unknown) {
            // Without what was searched for.
            console.error(`The engine did not ask ${request.method} ${root}${request.path.split('?')[0]}`, problem);
            resolve({ status: 0, body: { code: FAILED } });
          }
        },
      );
      // An engine that did not start is told above.
      child.stdin?.on('error', () => undefined);
      child.stdin?.end(
        JSON.stringify({
          bootstrap,
          method: request.method,
          path: `${root}${request.path}`,
          body: request.body ?? null,
        }),
      );
    });
  };

const good = (answer: ProfileAnswer) => answer.status >= 200 && answer.status < 300;

/** What a refusal means for an app, in the names that the screens have words for. */
function explained(answer: ProfileAnswer, request: ProfileRequest): ProfileAnswer {
  const code = (answer.body as { code?: unknown } | null | undefined)?.code;
  if (answer.status === 404 && (request.method === 'GET' || code !== 'not_found'))
    return { status: 404, body: { code: 'server_too_old' } };
  // It does not know the choice of one photo.
  if (answer.status === 422 && request.body?.['slide'] !== undefined) return { status: 422, body: { code: 'server_too_old' } };
  if (answer.status === 401 && code !== 'app_not_connected') return { status: 401, body: { code: 'app_refused' } };
  return answer;
}

const plain = (text: string) => text.normalize('NFC').toLowerCase();

/** One page of a held list, found as the server finds it. */
export function search(profiles: readonly Profile[], query: URLSearchParams): ProfilePage {
  const text = plain((query.get('q') ?? '').trim().replace(/^@+/, ''));
  const state = query.get('state');
  const found = profiles.filter(
    (p) => (!state || p.state === state) && (plain(p.username).includes(text) || plain(p.folder ?? '').includes(text)),
  );
  const from = Number(query.get('cursor') ?? 0) || 0;
  const to = from + PAGE;
  return { profiles: found.slice(from, to), total: found.length, next_cursor: to < found.length ? String(to) : null };
}

/** Who is collected, in which order and into which folder. The counts of photos say nothing about that. */
const collected = (profiles: readonly Profile[]) =>
  JSON.stringify(profiles.map(({ username, state, folder, priority }) => [username, state, folder, priority]));

export class Directory {
  readonly #ask: Ask;
  readonly #changed: (another: boolean) => void;
  #profiles: Profile[] | undefined;
  #readAt = 0;
  /** Counts the changes, so a list read before one is not taken for the list after it. */
  #age = 0;
  #reading: { age: number; answer: Promise<ProfileAnswer> } | undefined;

  /** `changed` hears whenever the list was read, and whether it is another one than before: the owner
   * changed it here, or somebody did elsewhere. */
  constructor(ask: Ask, changed: (another: boolean) => void) {
    this.#ask = ask;
    this.#changed = changed;
  }

  /** Every profile that was not removed, the highest priority first. Absent until read. */
  get profiles(): readonly Profile[] | undefined {
    return this.#profiles;
  }

  async request(request: ProfileRequest): Promise<ProfileAnswer> {
    const { method, path } = request;
    // The skipped posts of one profile are not part of the list.
    if (method === 'GET' && path.startsWith('/')) return explained(await this.#ask(request), request);
    if (method === 'GET') {
      const query = new URLSearchParams(path.slice(1));
      if (query.get('state') === 'archived') return explained(await this.#ask(request), request);
      if (!this.#profiles || ticks.now() - this.#readAt > FRESH) {
        const answer = await this.read();
        if (!good(answer)) return answer;
      }
      return { status: 200, body: search(this.#profiles ?? [], query) };
    }
    const answer = explained(await this.#ask(request), request);
    // Without an answer the change may still have been made.
    if (good(answer) || answer.status === 409 || answer.status === 0 || answer.status >= 500) {
      this.#age += 1;
      this.#readAt = 0;
      if (good(answer)) this.#changed(true);
      void this.read();
    }
    return answer;
  }

  /** Read the list again. Whoever asks meanwhile gets the same reading. */
  read(): Promise<ProfileAnswer> {
    if (this.#reading?.age === this.#age) return this.#reading.answer;
    const reading = { age: this.#age, answer: this.#readAll(this.#age) };
    this.#reading = reading;
    void reading.answer.finally(() => {
      if (this.#reading === reading) this.#reading = undefined;
    });
    return reading.answer;
  }

  async #readAll(age: number): Promise<ProfileAnswer> {
    const all = new Map<number, Profile>();
    let cursor: string | null | undefined;
    for (let page = 0; page < MOST_PAGES; page++) {
      const request = { method: 'GET' as const, path: cursor ? `?cursor=${encodeURIComponent(cursor)}` : '' };
      const answer = explained(await this.#ask(request), request);
      const body = answer.body as Partial<ProfilePage> | null | undefined;
      if (!good(answer) || !Array.isArray(body?.profiles)) return good(answer) ? { status: 502 } : answer;
      for (const profile of body.profiles) all.set(profile.id, profile.work?.computer ? { ...profile, work: { ...profile.work, computer: plainName(profile.work.computer) } } : profile);
      cursor = body.next_cursor;
      if (!cursor) break;
    }
    // A change was made meanwhile: only the reading after it counts.
    if (age !== this.#age) return this.read();
    const before = this.#profiles;
    this.#profiles = [...all.values()];
    this.#readAt = ticks.now();
    this.#changed(!!before && collected(before) !== collected(this.#profiles));
    return { status: 200, body: {} };
  }
}
