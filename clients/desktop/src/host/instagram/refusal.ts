/** What Instagram itself said when it refused a request. Kept for the owner, decides nothing. */
import type { WebContents } from 'electron';
import { loadsPosts } from './instagram';

/** The last refusal: a 429 of a page or of a photo, or the notice that a page showed instead. */
export interface Refusal {
  /** Epoch milliseconds. */
  at: number;
  source: 'page' | 'photo' | 'notice';
  /** The words of the answer, only when there were any. */
  said?: string;
  /** The time that Instagram named with it. */
  retryAfterAt?: number;
}

const MOST = 300;
/** The answer and its words are told apart, one right after the other. */
const TOGETHER = 10_000;
const time = (value: unknown): value is number => Number.isSafeInteger(value) && Number(value) > 0 && Number(value) <= 8_640_000_000_000_000;

const plain = (text: unknown) => {
  // eslint-disable-next-line no-control-regex
  const words = typeof text === 'string' ? text.replace(/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u2028-\u202e\u2066-\u2069]+/g, ' ').trim() : '';
  return words && !words.includes('<') ? words.slice(0, MOST) : undefined;
};

/** The message of an answer. A whole page of HTML says nothing that can be quoted. */
export function wordsOf(body: string): string | undefined {
  try {
    const answer: unknown = JSON.parse(body);
    return typeof answer === 'object' && answer !== null ? plain((answer as Record<string, unknown>).message) : undefined;
  } catch {
    return body.length <= MOST ? plain(body) : undefined;
  }
}

/** The refusal after this news. Words and the bare answer can come in either order. */
export function refused(before: Refusal | undefined, now: Refusal): Refusal {
  const same = before && before.source === now.source && Math.abs(now.at - before.at) < TOGETHER;
  return same ? { ...before, ...now } : now;
}

/** Read back from this app's own file. */
export function keptRefusal(value: unknown): Refusal | undefined {
  if (typeof value !== 'object' || value === null) return;
  const { at, source, said, retryAfterAt } = value as Record<string, unknown>;
  if (!time(at) || (source !== 'page' && source !== 'photo' && source !== 'notice')) return;
  const words = plain(said);
  return { at, source, ...(words ? { said: words } : {}), ...(time(retryAfterAt) ? { retryAfterAt } : {}) };
}

/** Reads the answer that a page already got with a 429. It asks Instagram for nothing. */
export class RefusalWords {
  private readonly waiting = new Set<string>();
  constructor(
    private readonly line: Pick<WebContents['debugger'], 'sendCommand'>,
    private readonly say: (words: string) => void,
  ) {}
  heard(method: string, parameters: unknown): void {
    if (!method.startsWith('Network.')) return;
    const { requestId, type, response } = (parameters ?? {}) as { requestId?: unknown; type?: unknown; response?: { status?: unknown; url?: unknown; fromDiskCache?: unknown } };
    if (typeof requestId !== 'string') return;
    if (method === 'Network.responseReceived') {
      if (response?.status === 429 && response.fromDiskCache !== true && loadsPosts(String(response.url), type === 'Document', type === 'XHR' || type === 'Fetch')) this.waiting.add(requestId);
    } else if (method === 'Network.loadingFailed') this.waiting.delete(requestId);
    else if (method === 'Network.loadingFinished' && this.waiting.delete(requestId))
      void this.line.sendCommand('Network.getResponseBody', { requestId }).then(
        (answer: { body?: unknown; base64Encoded?: unknown }) => {
          const words = typeof answer.body === 'string' && answer.base64Encoded !== true ? wordsOf(answer.body) : undefined;
          if (words) this.say(words);
        },
        // The page may already be gone. Then only the status is known.
        () => undefined,
      );
  }
}
