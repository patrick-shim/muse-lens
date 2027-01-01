/** Whose work comes next: a profile or all of them, and stopped work that is put aside or taken up again. */
import type { DesktopState } from '../base/contracts';
import { ClientFault } from '../base/protocol';
import type { Mode, RunOptions } from '../engine/types';
import { idleRun } from './recovery';
import type { Waiting } from './waiting';

export interface ChoosingParts {
  readonly state: DesktopState;
  readonly waiting: Waiting;
  launch(mode: Mode, input: RunOptions): void;
  /** Keeps what is chosen for the next start of the app, and tells it. */
  save(): void;
}

export class Choosing {
  constructor(private readonly parts: ChoosingParts) {}

  /** `visit`: it takes one share of its profile from now on. Work that was one before stays one. */
  retry(campaignId: string, jobId: string, { asked, visit }: { asked?: true; visit?: true } = {}): void {
    const { state, launch } = this.parts;
    if (state.connection.phase !== 'ready') throw new ClientFault('configuration');
    const r = state.recovery.current;
    if (
      !r ||
      r.campaign_id !== campaignId ||
      r.job_id !== jobId ||
      r.disposition !== 'retryable_failed' ||
      r.profile_username === null
    )
      throw new ClientFault('configuration');
    if (visit) state.visit = true;
    launch('retry', { expectedCampaignId: r.campaign_id, expectedJobId: jobId, ...(asked && { asked }), ...(state.visit && { visit: true as const }) });
  }

  saveCurrent(): void {
    const { state, waiting, launch } = this.parts;
    const r = state.recovery.current;
    if (!r || !state.recovery.canSave) throw new ClientFault('configuration');
    waiting.cancel();
    delete state.visit;
    launch('save-run', expected(r));
  }

  restore(campaignId: string): void {
    const { state, waiting, launch, save } = this.parts;
    if (state.recovery.current) throw new ClientFault('configuration');
    const r = state.recovery.saved.find((saved) => saved.campaign_id === campaignId);
    if (!r) throw new ClientFault('configuration');
    waiting.cancel();
    delete state.visit;
    state.run = idleRun('Restoring recovery; no download is starting');
    launch('restore-run', expected(r));
    // The owner chose whose work it is. That stays so, also if the server ended the work meanwhile.
    state.mode = r.profile_username === null ? 'all' : 'one';
    if (r.profile_username) state.selectedProfile = r.profile_username;
    save();
  }

  profile(name: string): void {
    const { state, save } = this.parts;
    if (state.recovery.current || !state.profiles.some((p) => p.username === name))
      throw new ClientFault('configuration');
    if (state.selectedProfile !== name || state.run.phase === 'needs_attention') state.run = idleRun('Choose Start when ready');
    state.selectedProfile = name;
    state.mode = 'one';
    delete state.visit;
    save();
  }

  mode(mode: DesktopState['mode']): void {
    const { state, save } = this.parts;
    if (state.recovery.current) throw new ClientFault('configuration');
    if (state.mode !== mode || state.run.phase === 'needs_attention') state.run = idleRun('Choose Start when ready');
    state.mode = mode;
    delete state.visit;
    save();
  }
}

/** The kept run that a mode is about, and no other. */
function expected(run: { campaign_id: string; job_id: string | null }): RunOptions {
  const options: RunOptions = { expectedCampaignId: run.campaign_id };
  if (run.job_id) options.expectedJobId = run.job_id;
  return options;
}
