import type { ClaimWaitReason, DesktopState } from './contracts';

export const claimWaitMessage =
  'The server has not granted browser access yet. Another job or browser client may be in use.';

export const claimWaitMessages: Record<ClaimWaitReason, string> = {
  browser_busy: claimWaitMessage,
  own_run_ending: 'The server still ends the last run of this app, which stopped without a goodbye. The same job continues by itself in about two minutes.',
  campaign_waiting: 'The server is checking whether this run can start. Your checkpoint is preserved.',
  claim_archive_unavailable: 'The photo archive is unavailable. Resume can continue once the server verifies the archive again.',
  claim_archive_disabled: 'The photo archive for this run is disabled. Check its configuration in Jobs.',
  claim_profile_unavailable: 'This profile is unavailable for server jobs. Check whether it is enabled in Jobs.',
  claim_processing: 'The server is settling previously submitted photos. Your checkpoint is preserved.',
  claim_not_due: 'The job is waiting for its next eligible start. Jobs shows when it is due.',
  claim_paused: 'The server job is paused. Open Jobs to review its status.',
  server_unreachable: 'The server does not answer yet. The same job continues by itself as soon as it does.',
  server_updating: 'The server is being updated or looked after. The same job continues by itself afterwards.',
};

export const claimWaitRecoveryGuidance =
  'To continue an existing job, choose Stop run, then Save for later and restore the matching job in Saved runs.';

export function isClaimWait(run: DesktopState['run']): boolean {
  return (run.phase === 'starting' || run.phase === 'working') && run.claimWait !== undefined;
}

/** Something goes on, and Stop would have something to stop. */
export function isActive(run: { readonly phase: string }): boolean {
  return ['starting', 'working', 'stopping'].includes(run.phase);
}

/** A run that only waits for the server, or for its turn, lets the computer sleep. */
export function keepsAwake(run: DesktopState['run']): boolean {
  return isActive(run) && !isClaimWait(run);
}
