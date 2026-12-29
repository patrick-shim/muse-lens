// Requests about profiles, the same for the server pages and the app. How they travel is
// the program's: `Send` is fetch with a session there and the engine with its key here.
import type { ErrorBody, Profile, ProfilePage, SkippedPage } from '../../../server/generated/web-v1';

/** A refused or failed request. `status` 0 means the server was not reached. */
export class Problem extends Error {
  constructor(
    readonly code: string,
    readonly status: number,
    /** The profile as it is now, with `profile_changed`. */
    readonly profile?: Profile,
    readonly retryable = false,
  ) {
    super(code);
  }
}

export const isProblem = (error: unknown): error is Problem => error instanceof Problem;

/** What came back. `status` 0 means that no answer came. */
export type Answer = { status: number; body?: unknown };

/** The body of a good answer. Any other is thrown as a `Problem`. */
export function accepted(answer: Answer): unknown {
  const { status, body } = answer;
  // Without a code the server was not reached. Else the program of this computer failed.
  if (status === 0) throw new Problem((body as Partial<ErrorBody> | null | undefined)?.code ?? 'network', 0, undefined, true);
  if (status >= 200 && status < 300 && typeof body === 'object' && body !== null) return body;
  const refusal = (body ?? undefined) as (Partial<ErrorBody> & { profile?: Profile }) | undefined;
  throw new Problem(
    refusal?.code ?? (status === 401 ? 'unauthorized' : 'unknown'),
    status,
    refusal?.profile,
    refusal?.retryable ?? status >= 500,
  );
}

/** A version 4 UUID. `crypto.randomUUID` does not exist on the plain HTTP home address. */
export function newId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6]! & 0x0f) | 0x40;
  bytes[8] = (bytes[8]! & 0x3f) | 0x80;
  const hex = [...bytes].map((byte) => byte.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

/** The way a program sends a request. */
export type Send = (method: 'GET' | 'POST' | 'PUT', path: string, body?: object) => Promise<Answer>;

/** A repeat after this long is a new intention, so it gets a new ID. */
const REPEATS_FOR = 2 * 60_000;

/** Changes with their request IDs. One whose outcome is not known is repeated as the same. */
export function changer(send: Send) {
  const open = new Map<string, { id: string; at: number }>();
  return async <T = Profile>(
    method: 'POST' | 'PUT',
    path: string,
    content: Record<string, unknown>,
  ): Promise<T> => {
    const key = JSON.stringify([method, path, content]);
    const earlier = open.get(key);
    const request_id = earlier && Date.now() - earlier.at < REPEATS_FOR ? earlier.id : newId();
    open.set(key, { id: request_id, at: Date.now() });
    try {
      const body = accepted(await send(method, path, { ...content, request_id })) as T;
      open.delete(key);
      return body;
    } catch (error) {
      if (isProblem(error) && !error.retryable) open.delete(key);
      throw error;
    }
  };
}

export type ProfileRequests = {
  page(query: URLSearchParams): Promise<ProfilePage>;
  /** The posts of a profile that are not on the NAS with all of their photos. */
  skipped(profile: number, cursor?: string): Promise<SkippedPage>;
  /** `path` comes after the address of the profiles: empty, `/7` or `/7/pause`. */
  change(method: 'POST' | 'PUT', path: string, content: Record<string, unknown>): Promise<Profile>;
};

/** `send` gets paths after the address of the profiles. */
export const profileRequests = (send: Send): ProfileRequests => ({
  change: changer(send),
  async page(query) {
    const text = query.toString();
    return accepted(await send('GET', text ? `?${text}` : '')) as ProfilePage;
  },
  async skipped(profile, cursor) {
    return accepted(await send('GET', `/${profile}/skipped${cursor ? `?cursor=${cursor}` : ''}`)) as SkippedPage;
  },
});
