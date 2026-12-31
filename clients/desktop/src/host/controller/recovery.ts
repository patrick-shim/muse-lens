/** Shows the run that the server keeps for this computer, and only over what it said itself. */
import type { DesktopState } from '../base/contracts';
import type { Catalog } from '../base/protocol';
import { isActive } from '../base/run-presentation';
import { recoveryGuidance, restoredRecoveryPendingMessage, stands } from './words';

type Run = DesktopState['run'];

export class RecoveryView {
  /** What was said here last. Anything newer stays. */
  private said: { run: Run; phase: Run['phase']; message: string; updatedAt: string | null } | null =
    null;

  constructor(private readonly state: DesktopState) {}

  show(c: Catalog, previous: DesktopState['recovery']['current']): void {
    if (c.recovery) this.kept(c, c.recovery, previous);
    else this.none(previous, c.saved_runs);
  }
  private kept(c: Catalog, recovery: NonNullable<Catalog['recovery']>, previous: DesktopState['recovery']['current']): void {
    const { state } = this;
    const { run } = state;
    state.mode = recovery.profile_username === null ? 'all' : 'one';
    if (recovery.profile_username) state.selectedProfile = recovery.profile_username;
    const replaces =
      run.phase === 'idle' ||
      (run.phase === 'paused' && run.message === restoredRecoveryPendingMessage) ||
      this.saidLast(run) ||
      // Why it stood still when the app was closed says nothing about other work.
      (run.startedAt === null && !!previous && previous.campaign_id !== recovery.campaign_id);
    this.said = null;
    if (!replaces) return;
    // The server could not be asked about it. That is no end of the work, and it is asked again.
    const unasked = recovery.disposition === 'needs_attention';
    run.phase = unasked || recovery.disposition === 'resumable' ? 'paused' : 'needs_attention';
    run.message = unasked ? restoredRecoveryPendingMessage : recoveryGuidance(recovery, c.can_save_current, c.saved_runs.length);
    stands(run, recovery.disposition === 'cancelled' ? 'cancelled' : undefined);
    this.said = { run, phase: run.phase, message: run.message, updatedAt: run.updatedAt };
  }
  private none(before: DesktopState['recovery']['current'], saved: Catalog['saved_runs']): void {
    const { state } = this;
    const { run } = state;
    // The server ended the work for a reason that the run has just told, such as a private profile.
    // It stays until the owner does something. Work that was only put aside has nothing to tell.
    const tells =
      ['needs_attention', 'failed'].includes(run.phase) &&
      run.situation !== undefined &&
      run.situation !== 'paused' &&
      !this.saidLast(run) &&
      !saved.some((one) => one.campaign_id === before?.campaign_id);
    this.said = null;
    // Without a server there is no list, and that says nothing about the one who was chosen.
    if (state.profiles.length && !state.profiles.some((p) => p.username === state.selectedProfile))
      state.selectedProfile = '';
    if (before && !tells && !isActive(run) && run.phase !== 'completed')
      state.run = idleRun('Choose a server profile to begin');
  }
  private saidLast(run: Run): boolean {
    const { said } = this;
    return (
      said !== null &&
      said.run === run &&
      said.phase === run.phase &&
      said.message === run.message &&
      said.updatedAt === run.updatedAt
    );
  }
}

export function idleRun(message: string): Run {
  return { phase: 'idle', message, startedAt: null, updatedAt: null, progress: null };
}
