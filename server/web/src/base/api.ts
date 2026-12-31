// The /web/v1 requests of these screens.
import { accepted, changer, isProblem, profileRequests, type Answer, type Send } from 'muselens-ui';

export { isProblem };

/** Longest wait for an answer. A change that ran out of time may still have been saved. */
const PATIENCE = 20_000;

async function ask(path: string, init?: RequestInit): Promise<Answer> {
  try {
    const response = await fetch(path, {
      ...init,
      credentials: 'same-origin',
      cache: 'no-store',
      signal: AbortSignal.timeout(PATIENCE),
    });
    return { status: response.status, body: await response.json().catch(() => undefined) };
  } catch {
    return { status: 0 };
  }
}

export const get = async <T>(path: string) => accepted(await ask(path)) as T;

let token: string | undefined;
const csrf = async () => (token ??= (await get<{ csrf_token: string }>('/web/v1/session')).csrf_token);

/** Requests with the session of this browser. */
const send: Send = async (method, path, body) => {
  if (!body) return ask(path);
  const once = async () =>
    ask(path, {
      method,
      headers: { 'content-type': 'application/json', 'x-csrf-token': await csrf() },
      body: JSON.stringify(body),
    });
  const answer = await once();
  if ((answer.body as { code?: string } | undefined)?.code !== 'invalid_csrf') return answer;
  // Signed in again in another tab: the session has another token.
  token = undefined;
  return once();
};

/** Ends the session of this browser, which leads to signing in. */
export async function signOut() {
  const once = async () => (await ask('/logout', { method: 'POST', body: new URLSearchParams({ csrf_token: await csrf() }) })).status;
  try {
    let status = await once();
    if (status === 403) {
      token = undefined;
      status = await once();
    }
    // It leads to the page for signing in, which is no answer of these requests.
    if (status < 200 || status >= 300) accepted({ status });
  } catch (error) {
    // Ended already, in another tab or by its age.
    if (!isProblem(error) || error.status !== 401) throw error;
  }
  location.assign('/login');
}
export const change = changer(send);
export const profiles = profileRequests((method, path, body) =>
  send(method, `/web/v1/profiles${path}`, body),
);
