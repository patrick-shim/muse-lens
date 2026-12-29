/** What the host tells: its state to the app, at most every few moments, and what happened as a line of the history. */
import type { News, Situation } from '../../../../../ui/src/words/words';
import type { Activity, DesktopState, Progress } from '../base/contracts';
import { isActive, isClaimWait } from '../base/run-presentation';
import { stands } from './words';

/** A run of all goes on without these profiles. */
const PASSED: Partial<Record<News, Situation>> = {
  private_passed: 'profile_private',
  gone_passed: 'profile_gone',
  whose_passed: 'profile_replaced',
  list_passed: 'list_unread',
};
const TOGETHER_MS = 35;
const LINES = 500;

export type Told = Partial<Pick<Activity, 'stage' | 'news' | 'count' | 'situation'>> & {
  preserveRunMessage?: boolean;
};

export class Telling {
  /** What the host is at, for the lines that do not say it. */
  stage: Activity['stage'] = 'system';
  private lines = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly state: DesktopState,
    private readonly publish: (state: DesktopState) => void,
  ) {}

  emit(): void {
    if (this.timer) return;
    this.timer = setTimeout(() => {
      this.timer = null;
      this.state.revision++;
      try {
        this.publish(structuredClone(this.state));
      } catch {
        // A failed renderer publication cannot change owned work or trace storage.
      }
    }, TOGETHER_MS);
  }

  event(level: Activity['level'], message: string, context: Told = {}): void {
    const { preserveRunMessage, stage = this.stage, ...told } = context;
    const now = new Date().toISOString();
    const { run } = this.state;
    const missed = told.news && PASSED[told.news];
    const profile = missed && run.progress?.profile;
    if (missed && profile) (run.passed ??= []).push({ name: profile, situation: missed });
    this.state.activity.push({
      id: ++this.lines,
      at: now,
      level,
      stage,
      message,
      ...told,
      ...(profile ? { profile } : {}),
    });
    this.state.activity = this.state.activity.slice(-LINES);
    if (isActive(run) && !isClaimWait(run) && !preserveRunMessage) {
      run.message = message;
      stands(run, told.news === 'review_asked' ? 'check_screen' : undefined);
      run.updatedAt = now;
    }
    this.emit();
  }

  progress(p: Progress): void {
    const { run } = this.state;
    run.progress = p;
    run.updatedAt = new Date().toISOString();
    run.phase = run.phase === 'stopping' ? 'stopping' : 'working';
    this.stage =
      p.phase === 'analysis' || p.phase === 'download' || p.phase === 'upload' || p.phase === 'verification'
        ? p.phase
        : 'campaign';
    this.emit();
  }

  close(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
  }
}
