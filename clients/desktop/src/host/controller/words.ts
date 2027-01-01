/** The words for an error and for a run that is kept. */
import type { Situation } from '../../../../../ui/src/words/words';
import { ClientFault, type Catalog } from '../base/protocol';

const unknown = 'The operation could not complete; recovery is preserved';
export const restoredRecoveryPendingMessage = 'Preserved recovery; checking server availability';

const messages: Record<string, string> = {
  busy: 'Wait for the current operation to settle',
  browser_quarantined:
    'Restart MuseLens to restore the browser; your campaign and photos are preserved',
  cancelled: 'Work stopped; recovery is preserved',
  timeout: 'The operation exceeded its deadline; recovery is preserved',
  configuration: 'Check the selected profile or connection configuration',
  protocol: 'The client refused an invalid response; recovery is preserved',
  navigation_failed: 'Instagram navigation did not complete; review the browser',
  post_route_refused: 'Instagram opened a different route for this post',
  other_site: 'Instagram sent the page on to another site',
  account_switch_failed:
    'MuseLens could not clear the Instagram sign-in. You can try switching again.',
  unavailable: 'The required client component is unavailable',
  stale_session: 'The browser document changed; recovery is preserved',
  processing_failed: 'Local image processing could not complete',
};

export function situationOf(error: unknown): Situation {
  const code = error instanceof ClientFault ? error.code : '';
  if (code === 'cancelled') return 'paused';
  if (code === 'browser_quarantined') return 'page_ended';
  return code === 'processing_failed' ? 'detector_broken' : 'problem';
}

/** What the owner reads of an error. `busy` says what it is that goes on. */
export function wordsOf(error: unknown, busy: () => string | undefined): string {
  if (!(error instanceof ClientFault)) return unknown;
  return (error.code === 'busy' ? busy() : undefined) ?? messages[error.code] ?? unknown;
}

/** The situation of a state that is told anew. None takes away the last one. */
export function stands(what: { situation?: Situation }, situation: Situation | undefined): void {
  if (situation) what.situation = situation;
  else delete what.situation;
}

export function recoveryGuidance(
  current: NonNullable<Catalog['recovery']>,
  canSave: boolean,
  savedCount: number,
): string {
  const status =
    current.disposition === 'resumable'
      ? 'This run is preserved. Choose Resume to continue.'
      : current.disposition === 'retryable_failed'
        ? current.profile_username && current.job_id
          ? 'This run failed. Choose Review retry to retry this profile.'
          : 'This run failed and cannot be retried here.'
        : 'This run was cancelled and cannot resume.';
  const next = canSave
    ? 'Choose Save for later, then select a profile and Start a new run.'
    : savedCount === 768
      ? 'Saved runs is full (768). Keep this checkpoint and review Saved runs before switching profiles.'
      : 'Save for later is unavailable. Refresh status or check Activity before switching profiles.';
  return `${status} ${next}`;
}
