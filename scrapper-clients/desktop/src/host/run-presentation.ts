import type { AcquisitionSkip, ClaimWaitReason, DesktopState } from './contracts';

export const claimWaitMessage =
  'The server has not granted browser access yet. Another job or browser client may be in use.';

export const claimWaitMessages: Record<ClaimWaitReason, string> = {
  browser_busy: claimWaitMessage,
  campaign_waiting: 'The server is checking whether this run can start. Your checkpoint is preserved.',
  claim_archive_unavailable: 'The photo archive is unavailable. Resume can continue once the server verifies the archive again.',
  claim_archive_disabled: 'The photo archive for this run is disabled. Check its configuration in Jobs.',
  claim_profile_unavailable: 'This profile is unavailable for server jobs. Check whether it is enabled in Jobs.',
  claim_processing: 'The server is settling previously submitted photos. Your checkpoint is preserved.',
  claim_not_due: 'The job is waiting for its next eligible start. Jobs shows when it is due.',
  claim_paused: 'The server job is paused. Open Jobs to review its status.',
  server_unreachable: 'The server does not answer yet. The same job continues by itself as soon as it does.',
  server_updating: 'The server is being updated. The same job continues by itself afterwards.',
};

export const claimWaitRecoveryGuidance =
  'To continue an existing job, choose Stop run, then Save for later and restore the matching job in Saved runs.';

export function isClaimWait(run: DesktopState['run']): boolean {
  return (run.phase === 'starting' || run.phase === 'working') && run.claimWait !== undefined;
}

/** A run that only waits for the server, or for its turn, lets the computer sleep. */
export function keepsAwake(run: DesktopState['run']): boolean {
  return ['starting', 'working', 'stopping'].includes(run.phase) && !isClaimWait(run);
}

export function scheduledResumeDetail(run: DesktopState['run']): string | null {
  if (run.retryAt === undefined) return null;
  const date = new Date(run.retryAt);
  if (!Number.isFinite(date.getTime())) return 'Automatic resume scheduled';
  const localTime = date.toLocaleString(undefined, {
    month: 'short',
    day: 'numeric',
    year: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
    timeZoneName: 'short',
  });
  return `Automatic resume after ${localTime}`;
}

const phaseDetails: Record<DesktopState['run']['phase'], string> = {
  idle: 'Ready',
  starting: 'Preparing campaign',
  working: 'Working',
  stopping: 'Settling owned work',
  paused: 'Paused',
  completed: 'Completed',
  needs_attention: 'Needs attention',
  failed: 'Failed',
};

export function runDetail(run: DesktopState['run']): string {
  const p = run.progress;
  const ownershipSkipped = p?.ownership_skipped_count ?? 0;
  const acquisitionSkipped = p?.acquisition_skipped_count ?? 0;
  const skipped = ownershipSkipped + acquisitionSkipped;
  const done = p ? p.history_terminal + p.posts_processed + skipped : null;
  if (run.phase === 'completed' && skipped > 0)
    return `${done}/${p?.scope_total} posts · ${skipped} ${acquisitionSkipped > 0 ? 'skipped' : 'ownership skips'}`;
  if (p && !p.coverage_closed && p.scope_total !== null)
    return `${done} processed · ${p.scope_total} registered · ${p.unresolved_count} unresolved`;
  return p?.scope_total !== null && p?.scope_total !== undefined
    ? `${done}/${p.scope_total} posts`
    : p
      ? `${p.discovered} discovered`
      : isClaimWait(run)
        ? 'Waiting for profile access'
        : phaseDetails[run.phase];
}

export function acquisitionSkipReason(skip: AcquisitionSkip): string {
  const reasons: Record<AcquisitionSkip['reason'], string> = {
    navigation_failed: 'Post could not be opened',
    publication_unavailable: 'Publication details unavailable',
    media_unavailable: 'Photo or video unavailable',
    carousel_incomplete: 'Carousel could not be read reliably',
    download_failed: 'Original photo unavailable',
    analysis_failed: 'Photo analysis failed',
    membership_unverified: 'Registered post could not be verified in this profile',
    membership_unavailable: 'Registered post is unavailable',
  };
  return reasons[skip.reason];
}
