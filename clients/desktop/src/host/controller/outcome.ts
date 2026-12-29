/** What the end of the engine says about limits and waits. Nothing here changes anything. */
import type { BrowserHost } from '../browser/browser';
import type { Outcome } from '../engine/types';
import type { Situation } from '../../../../../ui/src/words/words';
import { paceWait, type PaceReason, type PaceWait } from '../instagram/pace';

/** The engine stopped before it claimed a job or wrote anything. The same resume may be tried again. */
export function endedBeforeClaim(outcome: Outcome): boolean {
  return (
    outcome.transportValid &&
    !outcome.stopped &&
    outcome.exitCode === 1 &&
    !outcome.result.ok &&
    Object.keys(outcome.result.summary).length === 1 &&
    outcome.result.summary['preclaim_wait'] === 1
  );
}

/** What the engine says when it cannot read a page, whatever the reason. */
const PAGE_UNREAD: readonly (Situation | undefined)[] = ['posts_unread', 'page_changed', 'list_unread', 'problem'];

/** The engine only knows that it could not read on. A page that broke down is why. */
export function whyEnded({ result }: Outcome, pageLost: boolean): Situation | undefined {
  return pageLost && PAGE_UNREAD.includes(result.situation) ? 'page_ended' : result.situation;
}

const rateLimitFlags = [
  'rate_limited',
  'rate_limit_browser_response',
  'rate_limit_page_notice',
  'rate_limit_photo',
  'rate_limit_server',
] as const;
export type RateLimitFlag = (typeof rateLimitFlags)[number];

export function rateLimitResult(outcome: Outcome): RateLimitFlag | undefined {
  if (!outcome.transportValid || outcome.stopped || outcome.exitCode !== 1 || outcome.result.ok)
    return undefined;
  const summary = paceWait(outcome.result.summary)?.rest ?? {};
  return rateLimitFlags.find(
    (flag) =>
      summary[flag] === 1 &&
      (Object.keys(summary).length === 1 ||
        (flag === 'rate_limit_photo' &&
          Object.keys(summary).length === 2 &&
          validRetryTime(summary['retry_after_at_ms']))),
  );
}

export function paceResult(outcome: Outcome): PaceWait | null {
  if (!outcome.transportValid || outcome.stopped || outcome.exitCode !== 1 || outcome.result.ok)
    return null;
  const found = paceWait(outcome.result.summary);
  if (!found?.wait) return null;
  if (Object.keys(found.rest).length === 0) return found.wait;
  if (rateLimitResult(outcome) === undefined) return null;
  // After a 429 no wait is a mere pause.
  return isPause(found.wait.reason) ? { ...found.wait, reason: 'pace_slow_down' } : found.wait;
}

/** Nothing went wrong. The owner may use the browser meanwhile. */
export function isPause(reason: PaceReason | null): boolean {
  return reason === 'pace_limit' || reason === 'pace_rest' || reason === 'app_update';
}

export function validRetryTime(value: number | undefined): value is number {
  return value !== undefined && Number.isSafeInteger(value) && value > 0 && value <= 8.64e15;
}

export function restrictionEvidence(
  flag: RateLimitFlag,
  response: ReturnType<BrowserHost['rateLimitResponse']>,
): string {
  switch (flag) {
    case 'rate_limit_browser_response':
      if (response === null)
        return 'The page reported HTTP 429. MuseLens could not verify the current request.';
      if (response.source === 'network') return 'Instagram returned HTTP 429 over the network.';
      if (response.source === 'cache') return 'Chromium reported a cached Instagram HTTP 429.';
      if (response.source === 'service_worker')
        return 'Chromium reported an Instagram HTTP 429 served by a service worker.';
      return 'Chromium reported an Instagram HTTP 429. Response source unverified.';
    case 'rate_limit_page_notice':
      return 'Instagram displayed a rate-limit notice.';
    case 'rate_limit_photo':
      return 'The Instagram photo host returned HTTP 429.';
    case 'rate_limit_server':
      return 'The MuseLens server returned HTTP 429.';
    case 'rate_limited':
      return 'MuseLens detected a possible rate limit. Response source unverified.';
  }
}
