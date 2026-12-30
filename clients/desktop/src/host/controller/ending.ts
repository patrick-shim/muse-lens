/** The end of a mode of the engine: how it is shown and told, and what is left to do after it. */
import type { BrowserHost } from '../browser/browser';
import type { Activity, DesktopState } from '../base/contracts';
import type { Mode, Outcome, RunOptions } from '../engine/types';
import type { PaceWait } from '../instagram/pace';
import type { Catalog } from '../base/protocol';
import { claimWaitMessages } from '../base/run-presentation';
import {
  endedBeforeClaim,
  isPause,
  paceResult,
  rateLimitResult,
  restrictionEvidence,
  type RateLimitFlag,
  whyEnded,
} from './outcome';
import { lookForServer, waitsToConnect } from './server-address';
import { automaticAttempts, type Cooldown, type Waiting } from './waiting';
import { situationOf, stands } from './words';

/** Modes that only look at the server. */
export const looks: readonly Mode[] = ['profiles', 'check', 'enroll'];
const medium: Intl.DateTimeFormatOptions = { dateStyle: 'medium', timeStyle: 'short' };

/** What a finished mode leaves to do. */
export interface After {
  refresh: boolean;
  /** The run goes on by itself later. */
  pending: Cooldown | null;
  /** The answer that a wait may be verified with. */
  catalog: Catalog | null;
  /** The engine broke down before it could say anything, so nothing is known of the kept job. */
  unanswered?: boolean;
}
export const nothing = (): After => ({ refresh: false, pending: null, catalog: null });

export interface EndingHost {
  readonly state: DesktopState;
  readonly browser: BrowserHost;
  readonly waiting: Waiting;
  /** The file that says which server this computer is connected to. */
  readonly bootstrap: string;
  event(
    level: Activity['level'],
    message: string,
    context: Partial<Pick<Activity, 'stage' | 'situation'>> & { preserveRunMessage?: boolean },
  ): void;
  /** The words for an error, as things stand now. */
  message(error: unknown): string;
}

export class Endings {
  constructor(private readonly host: EndingHost) {}

  /**
   * The end of a run: how it is shown, and whether it goes on by itself. What is left to do is
   * in `after` as soon as it is sure, so an error on the way does not lose a wait.
   */
  async run(
    input: RunOptions,
    outcome: Outcome,
    began: { automatic: Cooldown | null; epoch: number; preservedRun: DesktopState['run'] },
    after: After,
  ): Promise<void> {
    const { automatic, epoch, preservedRun } = began;
    // An engine that broke down cannot tell any more that Instagram asked for a break.
    const limit =
      outcome.result.situation === 'engine_ended' && this.host.browser.rateLimitResponse()
        ? 'rate_limit_browser_response'
        : rateLimitResult(outcome);
    const pace = paceResult(outcome);
    const response =
      limit === 'rate_limit_browser_response' ? this.host.browser.rateLimitResponse() : null;
    const situation = whyEnded(outcome, this.host.browser.pageLost);
    await this.host.browser.endInvocation();
    const untouched = automatic !== null && this.host.waiting.untouched(automatic);
    if (automatic) this.host.waiting.release(automatic);
    const { run } = this.host.state;
    run.phase = outcome.result.ok ? 'completed' : outcome.stopped ? 'paused' : 'needs_attention';
    const blocker = run.claimWait;
    run.message =
      blocker && outcome.transportValid && !outcome.result.ok && !outcome.stopped
        ? claimWaitMessages[blocker]
        : outcome.result.message;
    delete run.claimWait;
    stands(run, situation);
    if (outcome.result.misfit) run.misfit = outcome.result.misfit;
    else delete run.misfit;
    run.updatedAt = new Date().toISOString();
    after.refresh = true;
    if (limit === 'rate_limit_photo' || limit === 'rate_limit_page_notice') {
      const retry = outcome.result.summary['retry_after_at_ms'];
      this.host.state.refused = {
        at: Date.now(),
        source: limit === 'rate_limit_photo' ? 'photo' : 'notice',
        ...(limit === 'rate_limit_photo' && retry ? { retryAfterAt: retry } : {}),
      };
    }
    if (limit) {
      const evidence = restrictionEvidence(limit, response);
      run.message =
        limit === 'rate_limit_server' || pace?.reason === 'pace_stopped'
          ? `${evidence} ${outcome.result.message}`
          : evidence;
    }
    // Another epoch: the owner ended the wait while this ran.
    const alone = epoch === this.host.waiting.epoch;
    if (pace) {
      if (alone)
        after.pending = this.host.waiting.afterPace(input, automatic?.attempts ?? 0, pace, run.message);
      if (!after.pending && pace.seconds !== null)
        run.message += ` Resume is possible after ${new Date(
          Date.now() + pace.seconds * 1000,
        ).toLocaleString(undefined, medium)}.`;
    } else if (alone && limit && limit !== 'rate_limit_server' && limit !== 'rate_limited') {
      const attempts = automatic ? automatic.attempts + 1 : 0;
      const retryTime =
        limit === 'rate_limit_photo'
          ? outcome.result.summary['retry_after_at_ms']
          : response?.source === 'network'
            ? response.retryAfterAt
            : undefined;
      after.pending = this.host.waiting.afterLimit(input, attempts, run.message, retryTime);
      if (attempts >= automaticAttempts) {
        run.message += ' Automatic resume ended. Your progress is preserved.';
        stands(run, 'gave_up');
      }
    } else if (
      // Nothing was claimed and nothing written, so the same attempt goes on.
      alone &&
      untouched &&
      endedBeforeClaim(outcome) &&
      this.host.waiting.again(automatic, preservedRun)
    ) {
      after.refresh = false;
    }
    if (after.pending) this.host.waiting.rests(after.pending);
    if (limit || pace) this.toldOfLimit(outcome, limit, pace, after.pending);
    else this.told(outcome);
  }
  /** Instagram or the shared pace asked for a break. */
  private toldOfLimit(
    outcome: Outcome,
    limit: RateLimitFlag | undefined,
    pace: PaceWait | null,
    pending: Cooldown | null,
  ): void {
    const { run } = this.host.state;
    // It was to go on by itself, and does not.
    const refused = limit ? limit !== 'rate_limit_server' : pace?.reason === 'pace_slow_down';
    if (!pending && refused && run.situation !== 'gave_up') stands(run, 'rate_limit_stopped');
    const situation = pending
      ? (outcome.result.situation ?? 'too_many_requests')
      : run.situation;
    this.host.event(pace && isPause(pace.reason) ? 'info' : 'warning', pending?.message ?? run.message, {
      ...(situation ? { situation } : {}),
      stage: limit === 'rate_limit_server' ? 'connection' : 'campaign',
      preserveRunMessage: true,
    });
  }
  private told({ result, stopped }: Outcome): void {
    this.host.event(
      result.ok || stopped ? 'info' : 'warning',
      result.message,
      result.situation ? { situation: result.situation } : {},
    );
  }
  /** The end of a mode that collects nothing. */
  look(mode: Mode, outcome: Outcome): After {
    const after = this.shown(mode, outcome);
    this.told(outcome);
    return after;
  }
  private shown(mode: Mode, outcome: Outcome): After {
    const { result, stopped, transportValid, exitCode, catalog } = outcome;
    if (!looks.includes(mode)) {
      this.host.state.run.message = result.message;
      return { refresh: result.ok, pending: null, catalog: null };
    }
    const { connection } = this.host.state;
    connection.phase = result.ok ? 'ready' : 'error';
    connection.message = result.message;
    const unread = !result.ok && !stopped && !transportValid;
    stands(connection, unread ? 'server_unread' : result.situation);
    const before = connection.server;
    lookForServer(connection, this.host.bootstrap);
    if (mode === 'enroll' && result.ok && before && before !== connection.server && result.summary.enrollments === 0) connection.moved = true;
    // The owner waits no longer. Nothing went wrong, and a connection of before still stands.
    const calledOff = mode === 'enroll' && !result.ok && (stopped || result.situation === 'paused');
    if (calledOff) {
      connection.phase = 'unknown';
      stands(connection, undefined);
    }
    // What was asked for came to nothing. The connection of before is looked at again, unless a
    // server that was away at the start of the app is still to be asked.
    const refused = mode === 'enroll' && !result.ok && !calledOff;
    if (refused) stands(connection, (connection.refusal = connection.situation ?? 'problem'));
    const asksOn = connection.asksOn && waitsToConnect(this.host.bootstrap);
    const verifies =
      mode === 'profiles' &&
      transportValid &&
      !stopped &&
      ((exitCode === 0 && result.ok) ||
        (exitCode === 1 &&
          !result.ok &&
          Object.keys(result.summary).length === 0 &&
          catalog?.cooldown_readiness === 'temporarily_unverified'));
    return {
      refresh: (result.ok && mode !== 'profiles') || ((calledOff || (refused && !asksOn)) && connection.bootstrapSelected),
      pending: null,
      catalog: verifies ? catalog : null,
      unanswered: !stopped && result.situation === 'engine_ended',
    };
  }
  async failed(mode: Mode, running: boolean, error: unknown): Promise<void> {
    const situation = situationOf(error);
    if (running) {
      await this.host.browser.endInvocation();
      const { run } = this.host.state;
      run.phase = 'needs_attention';
      run.message = this.host.message(error);
      stands(run, situation);
      run.updatedAt = new Date().toISOString();
    } else if (looks.includes(mode)) {
      const { connection } = this.host.state;
      connection.phase = 'error';
      connection.message = this.host.message(error);
      stands(connection, situation);
    }
    this.host.event('error', this.host.message(error), { situation });
  }
}
