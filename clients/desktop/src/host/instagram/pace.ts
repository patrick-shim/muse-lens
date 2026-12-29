/**
 * The app's part of the shared pace. It counts what the owner does by hand, notices a 429
 * on any page, and says who is signed in. It also keeps a wait of the server over a
 * restart. The engine asks the server and decides nothing without it.
 */
import { randomUUID } from 'node:crypto';
import type { OnCompletedListenerDetails, OnErrorOccurredListenerDetails, Session } from 'electron';
import { HOME, loadsPosts, onInstagram } from './instagram';
import { retryAfterTime } from './rate-limit-response';

const handScrollMs = 3_000;
const longestTime = 8_640_000_000_000_000;

const calledOff = ['net::ERR_ABORTED', 'net::ERR_BLOCKED_BY_CLIENT'];
/** A filter of the network or of the computer may keep a page from a host for good, in these ways. */
const filtered = /^net::ERR_(?:NAME_|ADDRESS_|CONNECTION_REFUSED)/;

const loads = ({ url, resourceType }: { url: string; resourceType: string }) => loadsPosts(url, resourceType === 'mainFrame', resourceType === 'xhr');

/** When a page last got a 429, and the time that Instagram named with it. */
export interface SlowDown {
  at_ms: number;
  retry_after_at_ms: number | null;
}
/** Only numbers since the app was opened, and the number of the signed-in account. */
export class PaceFacts {
  private readonly opened = randomUUID();
  private byHand = 0;
  private failed = 0;
  /** The last page got no answer at all, and nothing did since. */
  private unreachable = false;
  /** The page that is shown asked for something and never got it, so it may show less than there is. */
  private cut = false;
  /** The hosts that answered since the app was opened, so nothing keeps pages from them for good. */
  private readonly hosts = new Set<string>();
  private lastPage = '';
  private lastScroll = Number.NEGATIVE_INFINITY;
  slowDown: SlowDown | null = null;

  constructor(
    private readonly session: Session,
    private readonly slowedDown: () => void,
  ) {}
  /** An answer from the network. Only an error of a page or of its data counts. */
  answered(
    details: Pick<
      OnCompletedListenerDetails,
      'statusCode' | 'url' | 'resourceType' | 'responseHeaders'
    >,
  ): void {
    this.hosts.add(new URL(details.url).host);
    if (!loads(details)) return;
    this.unreachable = false;
    if (details.statusCode < 400) return;
    this.failed++;
    if (details.statusCode !== 429) return;
    const now = Date.now();
    const headers = Object.fromEntries(
      Object.entries(details.responseHeaders ?? {}).map(([name, values]) => [
        name,
        values.length === 1 ? values[0] : undefined,
      ]),
    );
    const retryAfter = retryAfterTime(headers, now);
    this.slowDown = {
      at_ms: now,
      retry_after_at_ms:
        retryAfter !== undefined && retryAfter > 0
          ? retryAfter
          : (this.slowDown?.retry_after_at_ms ?? null),
    };
    this.slowedDown();
  }
  /** No answer. What the page or this app called off did not fail. */
  unanswered(
    details: Pick<OnErrorOccurredListenerDetails, 'error' | 'url' | 'resourceType'>,
  ): void {
    if (calledOff.includes(details.error)) return;
    const shown = loads(details) || ['script', 'image', 'media'].includes(details.resourceType);
    // What came and was held back is no lost answer, as with a photo that is not there any more.
    const lost = !details.error.startsWith('net::ERR_BLOCKED_BY_') && (!filtered.test(details.error) || this.hosts.has(new URL(details.url).host));
    if (shown && lost) this.cut = true;
    if (!loads(details)) return;
    this.failed++;
    // A single lost request of a page that is there says nothing about the way.
    if (details.resourceType === 'mainFrame') this.unreachable = true;
  }
  /** Every page that the browser shows. The pages of a run have permits of their own. */
  page(address: string, byHand: boolean, opened = false): void {
    const url = onInstagram(address);
    const page = url === null ? '' : url.pathname;
    if (opened || page !== this.lastPage) this.cut = false;
    if (byHand && url !== null && page !== this.lastPage) this.byHand++;
    this.lastPage = page;
  }
  /** The program scrolls without the wheel, so this is always the owner. */
  scrolled(address: string): void {
    const now = performance.now();
    if (now - this.lastScroll < handScrollMs || onInstagram(address) === null) return;
    this.lastScroll = now;
    this.byHand++;
  }
  /** After a failed one, the end of the page is not the end of the profile. */
  async read(requests: number, page_lost = false): Promise<string> {
    return JSON.stringify({
      v: 1,
      session: this.opened,
      login: await this.login(),
      requests,
      failed: this.failed,
      by_hand: this.byHand,
      slow_down: this.slowDown,
      unreachable: this.unreachable,
      page_lost: page_lost || this.cut,
    });
  }
  private async login(): Promise<string | null> {
    const cookies = await this.session.cookies.get({ url: HOME });
    const value = (name: string): string =>
      cookies.find((cookie) => cookie.name === name)?.value ?? '';
    const number = value('ds_user_id');
    return value('sessionid') !== '' && /^[1-9][0-9]{0,19}$/.test(number) ? number : null;
  }
}

const reasons = [
  'pace_limit',
  'pace_rest',
  'pace_slow_down',
  'pace_stopped',
  // The run made way for the next version of the app, which goes on with it.
  'app_update',
] as const;
export type PaceReason = (typeof reasons)[number];
/** Without seconds only the owner goes on. */
export type PaceWait = { reason: PaceReason; seconds: number | null };

/**
 * Take the shared pace out of the engine's closed result. Undefined means that the result
 * contradicts itself and starts nothing.
 */
export function paceWait(
  summary: Record<string, number>,
): { wait: PaceWait | null; rest: Record<string, number> } | undefined {
  const rest = { ...summary };
  const named = reasons.filter((reason) => Object.hasOwn(summary, reason));
  for (const name of [...reasons, 'pace_wait_seconds']) delete rest[name];
  const seconds = summary['pace_wait_seconds'] ?? null;
  const reason = named[0];
  if (reason === undefined) return seconds === null ? { wait: null, rest } : undefined;
  if (
    named.length !== 1 ||
    summary[reason] !== 1 ||
    (reason === 'pace_stopped') !== (seconds === null)
  )
    return undefined;
  return { wait: { reason, seconds }, rest };
}

/** A wait that goes on after the app was closed. */
export interface SavedWait {
  dueAt: number;
  /** Missing from an app before 0.00.26. */
  savedAt?: number;
  attempts: number;
  reason: PaceReason | null;
  profile: string | null;
  /** None until the app had a look at the new run. */
  target: { campaignId: string; jobId: string } | null;
  message: string;
}
export function slowDown(value: unknown): SlowDown | null {
  if (typeof value !== 'object' || value === null) return null;
  const { at_ms, retry_after_at_ms } = value as Record<string, unknown>;
  return time(at_ms) && (retry_after_at_ms === null || time(retry_after_at_ms))
    ? { at_ms, retry_after_at_ms }
    : null;
}
function time(value: unknown): value is number {
  return Number.isSafeInteger(value) && Number(value) > 0 && Number(value) <= longestTime;
}
export function savedWait(value: unknown): SavedWait | null {
  if (typeof value !== 'object' || value === null) return null;
  const { dueAt, savedAt, attempts, reason, profile, target, message } = value as Record<
    string,
    unknown
  >;
  const known = target as Record<string, unknown> | null | undefined;
  const id = (text: unknown): text is string =>
    typeof text === 'string' && /^[0-9a-f-]{36}$/.test(text);
  const named = reasons.find((name) => name === reason) ?? null;
  if (
    !time(dueAt) ||
    typeof attempts !== 'number' ||
    ![0, 1, 2, 3].includes(attempts) ||
    named !== reason ||
    (profile !== null && typeof profile !== 'string') ||
    typeof message !== 'string' ||
    message.length > 1_000
  )
    return null;
  const kept = {
    dueAt,
    ...(time(savedAt) ? { savedAt } : {}),
    attempts,
    reason: named,
    profile,
    message,
  };
  if (known === null) return { ...kept, target: null };
  if (typeof known !== 'object' || !id(known['campaignId']) || !id(known['jobId'])) return null;
  return { ...kept, target: { campaignId: known['campaignId'], jobId: known['jobId'] } };
}
