/** What the app still knows of its run and its wait after it was closed. */
import { join } from 'node:path';
import { isSituation, type Situation } from '../../../../../ui/src/words/words';
import type { BrowserHost } from '../browser/browser';
import type { DesktopState } from '../base/contracts';
import { savedWait, slowDown, type SavedWait } from '../instagram/pace';
import { keptRefusal } from '../instagram/refusal';
import { catalog, object, progress } from '../base/protocol';
import type { PrivateFiles } from '../base/system';
import { restoredRecoveryPendingMessage } from './words';

/** Includes the names of the posts that a long run skipped. */
const maximumBytes = 131_072;
const delayMs = 1500;

type Run = DesktopState['run'];
/** Why the work ended that now stands still until its owner does something. */
type Stopped = { phase: 'needs_attention' | 'failed'; message: string; situation: Situation };

/** An app of before refuses what it does not know, and the posts for the next turn are only of use at the end of a run. */
function kept(progress: Run['progress']): Run['progress'] {
  if (!progress || !('posts_left' in progress)) return progress;
  const { posts_left: _, ...known } = progress;
  return known;
}
function stoppedOf({ phase, message, situation }: Run): Stopped | null {
  // What the owner stopped needs no reason.
  if ((phase !== 'needs_attention' && phase !== 'failed') || !situation || situation === 'paused') return null;
  return { phase, message, situation };
}
function savedStop(value: unknown): Stopped | null {
  if (value === null || typeof value !== 'object') return null;
  const { phase, message, situation } = value as Record<string, unknown>;
  if ((phase !== 'needs_attention' && phase !== 'failed') || typeof message !== 'string' || !isSituation(situation)) return null;
  return { phase, message, situation };
}

export class KeptRun {
  private readonly path: string;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly state: DesktopState,
    private readonly browser: Pick<BrowserHost, 'lastSlowDown'>,
    private readonly files: PrivateFiles,
    operations: string,
    private readonly wait: { remember(wait: SavedWait): void; toKeep(): SavedWait | null },
    private readonly changed: () => void,
  ) {
    this.path = join(operations, 'desktop-state.json');
  }
  /** Nothing of it is sure until the server was asked. */
  restore(): void {
    const { state } = this;
    try {
      const input = this.files.read(this.path, maximumBytes);
      if (input === null) return;
      const s = object(input);
      if (s['format'] !== 1) return;
      const slow = (this.browser.lastSlowDown = slowDown(s['slowDown']));
      const before = keptRefusal(s['refused']) ?? (slow && keptRefusal({ at: slow.at_ms, source: 'page', retryAfterAt: slow.retry_after_at_ms }));
      if (before) state.refused = before;
      const { recovery, saved_runs } = catalog({
        v: 1,
        type: 'profiles',
        profiles: [],
        recovery: s['current'],
        saved_runs: s['saved'],
        can_save_current: false,
        cooldown_readiness: 'blocked',
      });
      state.recovery = {
        current: recovery ? { ...recovery, disposition: 'needs_attention' } : null,
        saved: saved_runs.map((r) => ({ ...r, disposition: 'needs_attention' })),
        canSave: false,
      };
      if (recovery) {
        state.mode = recovery.profile_username === null ? 'all' : 'one';
        if (recovery.profile_username !== null) state.selectedProfile = recovery.profile_username;
        state.run.phase = 'paused';
        state.run.message = restoredRecoveryPendingMessage;
        // An app of before kept no such thing, and its work goes on whole.
        if (s['visit'] === true && recovery.profile_username !== null) state.visit = true;
      } else if (s['visit'] === true) state.visit = true;
      const wait = savedWait(s['wait']);
      // Nobody has done anything about it since, so it does not look as if the owner had paused.
      const stopped = recovery && !wait && savedStop(s['stopped']);
      if (stopped) Object.assign(state.run, stopped);
      // Closed before the first look at a new run, the next look finds its job.
      if (
        wait &&
        (wait.target === null ||
          (recovery?.campaign_id === wait.target.campaignId &&
            recovery.job_id === wait.target.jobId &&
            recovery.profile_username === wait.profile))
      )
        this.wait.remember(wait);
      if (
        s['progress'] !== null &&
        typeof s['progressCampaignId'] === 'string' &&
        s['progressCampaignId'] === recovery?.campaign_id
      )
        state.run.progress = progress(s['progress']);
    } catch {
      state.storageWarning = true;
    }
  }
  saveSoon(): void {
    if (this.timer) return;
    this.timer = setTimeout(() => {
      this.timer = null;
      this.save();
    }, delayMs);
  }
  save(): void {
    const { state } = this;
    try {
      this.files.write(
        this.path,
        {
          format: 1,
          timestamp: new Date().toISOString(),
          current: state.recovery.current,
          // Work that has just begun is not known as unfinished yet, and is a visit all the same.
          ...(state.visit && state.mode === 'one' ? { visit: true } : {}),
          saved: state.recovery.saved,
          progress: kept(state.run.progress),
          progressCampaignId: state.recovery.current?.campaign_id ?? null,
          phase: state.run.phase,
          stopped: state.recovery.current && stoppedOf(state.run),
          wait: this.wait.toKeep(),
          slowDown: this.browser.lastSlowDown ?? null,
          refused: state.refused ?? null,
        },
        maximumBytes,
      );
      state.storageWarning = false;
    } catch {
      state.storageWarning = true;
    }
    this.changed();
  }
  close(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.save();
  }
}
