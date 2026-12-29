/**
 * The run that waits to go on by itself: after a limit of Instagram, or because the shared
 * pace asks for it. It never starts anything but through the host, and the owner ends it with
 * Stop or by using the browser.
 */
import type { BrowserWindow, InputEvent } from 'electron';
import type { BrowserHost } from '../browser/browser';
import type { DesktopState } from '../base/contracts';
import type { RunOptions } from '../engine/types';
import type { PaceReason, PaceWait, SavedWait } from '../instagram/pace';
import { ClientFault, type Catalog } from '../base/protocol';
import { ticks } from '../base/ticks';
import type { After } from './ending';
import { isPause, validRetryTime } from './outcome';
import { stands } from './words';

/** After so many limits in a row a run does not go on by itself any more. */
export const automaticAttempts = 3;
const maximumTimerDelay = 2_147_483_647;
const cooldownIdleCheckMs = 30_000;
const cooldownReadRetryMs = 15 * 60_000;
const cooldownReadWindowMs = 8 * 60 * 60_000;
const paceCheckMs = 60_000;
const cooldownElapsed = (): number => process.uptime() * 1000;
export const automaticResumeCancelled =
  'Automatic resume cancelled. Your campaign and progress are preserved.';

type RecoveryTarget = { campaignId: string; jobId: string };
/** A run that goes on by itself when its time has come. */
export type Cooldown = {
  /** In `ticks`. */
  dueAt: number;
  dueElapsed: number;
  readinessDeadline: number | null;
  attempts: number;
  campaignId: string | undefined;
  /** None for a run over all profiles. */
  profile: string | null;
  /** What the server waits for. None when this app keeps the wait of a 429 alone. */
  reason: PaceReason | null;
  target: RecoveryTarget | null;
  timer: ReturnType<typeof setTimeout> | null;
  detachBrowser: (() => void) | null;
  message: string;
  /** How the run ended, until the server confirmed that it may go on by itself. */
  ended?: DesktopState['run']['phase'];
};
/** The resume that runs by itself, until the browser began with it. */
export type Attempt = { cooldown: Cooldown; browserRequested: boolean };

/** What the wait needs of the controller, and nothing else of it. */
export interface WaitingHost {
  readonly state: DesktopState;
  readonly browser: BrowserHost;
  readonly window: BrowserWindow;
  busy(): boolean;
  closing(): boolean;
  /** The first rest after a limit. Each further one in a row is longer by as much. */
  restHours(): number;
  /** Ask the server for the kept job, and verify the wait with the answer. */
  look(cooldown: Cooldown): void;
  resume(cooldown: Cooldown): void;
  stopForBrowser(): void;
  /** The server has given the waiting work to another computer, or the owner ended it there. */
  tookAway(): void;
  persist(): void;
  emit(): void;
}

export class Waiting {
  private cooldown: Cooldown | null = null;
  private attempt: Attempt | null = null;
  private epochs = 0;
  /** Of the last time the app was open, and for the next. */
  private kept: SavedWait | null = null;

  constructor(private readonly host: WaitingHost) {}

  get current(): Readonly<Cooldown> | null {
    return this.cooldown;
  }
  /** Another number means that the owner ended the wait meanwhile. */
  get epoch(): number {
    return this.epochs;
  }
  remember(wait: SavedWait): void {
    this.kept = wait;
  }
  /** Quit does not end a wait, unlike Stop and everything else that the owner does. */
  toKeep(): SavedWait | null {
    const cooldown = this.cooldown ?? this.attempt?.cooldown;
    if (!cooldown) return this.kept;
    const { dueAt, attempts, reason, profile, message, target } = cooldown;
    return {
      dueAt: ticks.shown(dueAt),
      savedAt: Date.now(),
      attempts,
      reason,
      profile,
      message,
      target,
    };
  }
  restore(): Cooldown | null {
    const wait = this.kept;
    this.kept = null;
    if (!wait) return null;
    // A clock that is behind the time of saving was put back meanwhile. All that was left then
    // is waited for, as nobody knows how much of it is over.
    const { dueAt, savedAt = 0 } = wait;
    const left = Math.max(0, dueAt - Math.max(Date.now(), savedAt));
    const cooldown: Cooldown = {
      dueAt: ticks.now() + left,
      dueElapsed: cooldownElapsed() + left,
      readinessDeadline: null,
      attempts: wait.attempts,
      campaignId: wait.target?.campaignId,
      profile: wait.profile,
      reason: wait.reason,
      target: wait.target,
      timer: null,
      detachBrowser: null,
      message: wait.message,
    };
    return this.arm(cooldown) ? cooldown : null;
  }
  close(): void {
    this.kept = this.toKeep();
    this.clear();
  }
  cancel(): void {
    this.clear(automaticResumeCancelled);
  }
  /** The owner uses the browser. That ends no mere pause, and nothing at all when it was lent to them. */
  interrupt(): void {
    if (this.cooldown && (this.host.browser.lent || isPause(this.cooldown.reason))) return;
    this.cancel();
  }
  /** Its timer stands still until the next look. */
  hold(): Cooldown | null {
    const cooldown = this.cooldown;
    if (cooldown?.timer) clearTimeout(cooldown.timer);
    if (cooldown) cooldown.timer = null;
    return cooldown;
  }
  /** The wait is over and becomes a run. Returns the job that it has to be. */
  take(cooldown: Cooldown): string {
    const current = this.host.state.recovery.current;
    const target = cooldown.target;
    if (
      this.cooldown !== cooldown ||
      !target ||
      current?.campaign_id !== target.campaignId ||
      current.job_id !== target.jobId
    )
      throw new ClientFault('configuration');
    this.clear();
    if (!this.watchBrowser(cooldown)) throw new ClientFault('unavailable');
    this.attempt = { cooldown, browserRequested: false };
    return target.jobId;
  }
  browserAsked(): Attempt | null {
    if (this.attempt) this.attempt.browserRequested = true;
    return this.attempt;
  }
  browserBegan(attempt: Attempt): void {
    if (this.attempt === attempt) this.release(attempt.cooldown);
  }
  /** The resume has not touched the browser. */
  untouched(cooldown: Cooldown | null): boolean {
    return (
      this.attempt !== null &&
      this.attempt.cooldown === cooldown &&
      !this.attempt.browserRequested
    );
  }
  /** The same resume waits once more, with the run as it was shown before it. */
  again(cooldown: Cooldown, run: DesktopState['run']): boolean {
    const { state } = this.host;
    if (!this.matches(state.recovery.current, cooldown) || !this.arm(cooldown)) return false;
    state.run = run;
    this.waitForReadiness(cooldown);
    return true;
  }
  /**
   * The rest is told with the end of the run, or the owner would be called for nothing. It is
   * still checked, and only a work that cannot go on by itself needs them.
   */
  rests(cooldown: Cooldown): void {
    const { run } = this.host.state;
    cooldown.ended = run.phase;
    run.phase = 'paused';
    this.showDue(run, cooldown);
  }
  /** What the server says of the kept job. */
  saw(catalog: Catalog): void {
    const cooldown = this.cooldown;
    if (!cooldown?.target) return;
    if (catalog.cooldown_readiness === 'blocked' || !this.matches(catalog.recovery, cooldown))
      this.notAlone(cooldown, catalog);
    else if (catalog.cooldown_readiness === 'ready' && !this.expireReadiness(cooldown))
      cooldown.readinessDeadline = null;
  }
  private profileOf(input: RunOptions): string | null {
    const current = this.host.state.recovery.current;
    return input.profile ?? (input.expectedCampaignId ? (current?.profile_username ?? null) : null);
  }
  /** The server says how long. After a 429 only a run of one profile goes on by itself. */
  afterPace(
    input: RunOptions,
    attempts: number,
    wait: PaceWait,
    message: string,
  ): Cooldown | null {
    if (wait.seconds === null) return null;
    if (!isPause(wait.reason) && this.profileOf(input) === null) return null;
    return this.schedule(input, attempts, wait.reason, wait.seconds * 1000, message);
  }
  afterLimit(
    input: RunOptions,
    attempts: number,
    evidence: string,
    retryAfterAt?: number,
  ): Cooldown | null {
    if (this.profileOf(input) === null || attempts >= automaticAttempts) return null;
    const hours = this.host.restHours() * (attempts + 1);
    const now = Date.now();
    const minimumDueAt = now + hours * 60 * 60_000;
    const reportedDueAt = validRetryTime(retryAfterAt) ? retryAfterAt : null;
    const dueAt = Math.max(minimumDueAt, reportedDueAt ?? 0);
    const reportedTime =
      reportedDueAt === null
        ? ''
        : new Date(reportedDueAt).toLocaleString(undefined, {
            dateStyle: 'medium',
            timeStyle: 'short',
          });
    const message =
      reportedDueAt === null
        ? `${evidence} MuseLens applied its ${hours}-hour cooldown.`
        : reportedDueAt > minimumDueAt
          ? `${evidence} Retry-After requested a wait until ${reportedTime} and sets the resume time.`
          : `${evidence} Retry-After requested a wait until ${reportedTime}. MuseLens's ${hours}-hour minimum sets the resume time.`;
    return this.schedule(input, attempts, null, dueAt - now, message);
  }
  private schedule(
    input: RunOptions,
    attempts: number,
    reason: PaceReason | null,
    delay: number,
    message: string,
  ): Cooldown | null {
    const current = this.host.state.recovery.current;
    const profile = this.profileOf(input);
    const knownJob =
      input.expectedJobId ??
      (input.campaignId &&
      current?.campaign_id === input.campaignId &&
      current.profile_username === profile
        ? current.job_id
        : null);
    const cooldown: Cooldown = {
      dueAt: ticks.now() + delay,
      dueElapsed: cooldownElapsed() + delay,
      readinessDeadline: null,
      attempts,
      campaignId: input.campaignId,
      profile,
      reason,
      target:
        input.campaignId && knownJob ? { campaignId: input.campaignId, jobId: knownJob } : null,
      timer: null,
      detachBrowser: null,
      message,
    };
    return this.arm(cooldown) ? cooldown : null;
  }
  private arm(cooldown: Cooldown): boolean {
    if (this.cooldown || this.attempt || !this.watchBrowser(cooldown)) return false;
    this.cooldown = cooldown;
    return true;
  }
  private watchBrowser(cooldown: Cooldown): boolean {
    const { browser, window } = this.host;
    if (this.host.closing() || browser.quarantined || window.isDestroyed()) return false;
    const contents = browser.contents;
    if (contents.isDestroyed()) return false;
    const onInput = (_event: unknown, event: InputEvent): void => {
      // A pause has no reason to end the run because the browser is used.
      if (
        !browser.lent &&
        !isPause(cooldown.reason) &&
        ['keyDown', 'rawKeyDown', 'mouseDown', 'mouseWheel', 'gestureScrollBegin'].includes(
          event.type,
        )
      )
        this.breakOff(cooldown);
    };
    // Its successor is there only after the one who replaces the page is done.
    const onDestroyed = (): void => queueMicrotask(() => this.followPage(cooldown));
    contents.on('input-event', onInput);
    contents.once('destroyed', onDestroyed);
    cooldown.detachBrowser = () => {
      contents.removeListener('input-event', onInput);
      contents.removeListener('destroyed', onDestroyed);
    };
    return true;
  }
  /**
   * The app itself puts a new page in the place of the old one, for the first run after it opened
   * and when the owner takes the page over. Nobody used the browser then.
   */
  private followPage(cooldown: Cooldown): void {
    if (this.cooldown !== cooldown && this.attempt?.cooldown !== cooldown) return;
    cooldown.detachBrowser?.();
    cooldown.detachBrowser = null;
    if (!this.watchBrowser(cooldown)) this.breakOff(cooldown);
  }
  private breakOff(cooldown: Cooldown): void {
    const runs = this.attempt?.cooldown === cooldown;
    if (!runs && this.cooldown !== cooldown) return;
    this.cancel();
    if (runs) this.host.stopForBrowser();
  }
  release(expected?: Cooldown): void {
    const attempt = this.attempt;
    if (!attempt || (expected && expected !== attempt.cooldown)) return;
    this.attempt = null;
    attempt.cooldown.detachBrowser?.();
    attempt.cooldown.detachBrowser = null;
  }
  /** The work cannot go on by itself. If that is seen at once, the run ends as it did. */
  private notAlone(cooldown: Cooldown, catalog: Catalog | null): void {
    const gone =
      catalog !== null &&
      (catalog.recovery === null || catalog.recovery.disposition === 'cancelled');
    if (gone) this.host.tookAway();
    if (cooldown.ended || !gone) this.givesUp(cooldown.ended);
    else this.cancel();
  }
  /** Nobody is there at the end of a rest, so work that then cannot go on calls the owner. */
  private givesUp(phase: DesktopState['run']['phase'] = 'needs_attention'): void {
    this.host.state.run.phase = phase;
    this.cancel();
    this.host.emit();
  }
  private clear(message?: string): void {
    this.epochs++;
    this.release();
    const cooldown = this.cooldown;
    if (!cooldown) return;
    this.cooldown = null;
    if (cooldown.timer !== null) clearTimeout(cooldown.timer);
    cooldown.timer = null;
    cooldown.detachBrowser?.();
    cooldown.detachBrowser = null;
    const { run } = this.host.state;
    delete run.retryAt;
    delete run.waitReason;
    if (message) {
      run.message = message;
      stands(run, undefined);
    }
    // Over also for the next time the app opens.
    this.host.persist();
    this.host.emit();
  }
  private matches(current: Catalog['recovery'], cooldown: Cooldown): boolean {
    return (
      current !== null &&
      current.job_id !== null &&
      current.profile_username === cooldown.profile &&
      (cooldown.campaignId === undefined || cooldown.campaignId === current.campaign_id) &&
      (!cooldown.target ||
        (cooldown.target.campaignId === current.campaign_id &&
          cooldown.target.jobId === current.job_id))
    );
  }
  private expireReadiness(cooldown: Cooldown): boolean {
    if (cooldown.readinessDeadline === null || cooldownElapsed() < cooldown.readinessDeadline)
      return false;
    this.host.state.run.phase = 'needs_attention';
    this.clear(
      'Automatic resume could not verify the preserved job. Check the connection or pending processing, then choose Resume.',
    );
    return true;
  }
  /** The monotonic clock may stand still during sleep. The server checks an early resume. */
  private remaining(cooldown: Cooldown): number {
    const remaining = cooldown.dueElapsed - cooldownElapsed();
    return cooldown.reason === null
      ? remaining
      : Math.min(remaining, cooldown.dueAt - ticks.now());
  }
  private waitFor(cooldown: Cooldown, delay: number): void {
    if (this.expireReadiness(cooldown)) return;
    const slices = cooldown.reason !== null && delay > paceCheckMs;
    cooldown.timer = setTimeout(
      () => {
        cooldown.timer = null;
        if (this.cooldown !== cooldown || this.host.closing()) return;
        if (slices) {
          this.showAgain(cooldown);
          this.waitFor(
            cooldown,
            cooldown.readinessDeadline === null
              ? Math.max(this.remaining(cooldown), 0)
              : delay - paceCheckMs,
          );
          return;
        }
        if (this.host.browser.quarantined || this.host.window.isDestroyed()) {
          this.givesUp();
          return;
        }
        if (this.expireReadiness(cooldown)) return;
        if (this.host.busy() || this.browserHasFocus()) {
          this.waitFor(cooldown, cooldownIdleCheckMs);
          return;
        }
        this.host.look(cooldown);
      },
      Math.min(
        slices ? paceCheckMs : delay,
        maximumTimerDelay,
        cooldown.readinessDeadline === null
          ? maximumTimerDelay
          : cooldown.readinessDeadline - cooldownElapsed(),
      ),
    );
  }
  private browserHasFocus(): boolean {
    const { contents, lent } = this.host.browser;
    if (lent) return true;
    return this.host.window.isFocused() && !contents.isDestroyed() && contents.isFocused();
  }
  verify(cooldown: Cooldown, { catalog, unanswered }: Pick<After, 'catalog' | 'unanswered'>): void {
    if (this.cooldown !== cooldown || this.host.closing()) return;
    if (unanswered) {
      this.waitForReadiness(cooldown);
      return;
    }
    const current = catalog?.recovery;
    if (
      !catalog ||
      !current ||
      !current.job_id ||
      catalog.cooldown_readiness === 'blocked' ||
      !this.matches(current, cooldown)
    ) {
      this.notAlone(cooldown, catalog);
      return;
    }
    delete cooldown.ended;
    // A temporary local projection only narrows the identity for later reads.
    // An authenticated ready result is still mandatory at the deadline.
    cooldown.target ??= { campaignId: current.campaign_id, jobId: current.job_id };
    this.host.persist();
    if (this.expireReadiness(cooldown)) return;
    if (catalog.cooldown_readiness !== 'ready') {
      this.waitForReadiness(cooldown);
      return;
    }
    cooldown.readinessDeadline = null;
    const remaining = this.remaining(cooldown);
    if (remaining > 0) {
      this.show(cooldown, cooldown.message);
      this.waitFor(cooldown, remaining);
      return;
    }
    if (this.host.window.isDestroyed() || this.host.browser.quarantined) {
      this.givesUp();
      return;
    }
    if (this.browserHasFocus()) {
      this.waitFor(cooldown, cooldownIdleCheckMs);
      return;
    }
    try {
      this.host.resume(cooldown);
    } catch (error: unknown) {
      // The owner opened the page a moment ago, and it still loads.
      if (error instanceof ClientFault && error.code === 'busy' && this.arm(cooldown)) {
        this.show(cooldown, cooldown.message);
        this.host.persist();
        this.waitFor(cooldown, cooldownIdleCheckMs);
      } else this.givesUp();
    }
  }
  private show(cooldown: Cooldown, message: string): void {
    const { run } = this.host.state;
    run.phase = 'paused';
    run.message = message;
    stands(run, undefined);
    this.showDue(run, cooldown);
    this.host.emit();
  }
  private showDue(run: DesktopState['run'], cooldown: Cooldown): void {
    run.retryAt = new Date(ticks.shown(cooldown.dueAt)).toISOString();
    if (cooldown.reason) run.waitReason = cooldown.reason;
    else delete run.waitReason;
  }
  /** The clock was put back meanwhile, so the wait ends at another time than was told. */
  private showAgain(cooldown: Cooldown): void {
    const { run } = this.host.state;
    const told = run.retryAt;
    if (told === undefined) return;
    this.showDue(run, cooldown);
    if (run.retryAt === told) return;
    this.host.persist();
    this.host.emit();
  }
  private waitForReadiness(cooldown: Cooldown): void {
    cooldown.readinessDeadline ??=
      Math.max(cooldown.dueElapsed, cooldownElapsed()) + cooldownReadWindowMs;
    if (this.expireReadiness(cooldown)) return;
    this.show(
      cooldown,
      `${cooldown.message} MuseLens is checking the preserved checkpoint before resuming.`,
    );
    const remaining = this.remaining(cooldown);
    this.waitFor(
      cooldown,
      remaining > 0 ? Math.min(remaining, cooldownReadRetryMs) : cooldownReadRetryMs,
    );
  }
}
