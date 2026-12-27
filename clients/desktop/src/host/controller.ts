import { dialog, nativeTheme, powerMonitor, shell } from 'electron';
import type { BrowserWindow, InputEvent } from 'electron';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { randomUUID } from 'node:crypto';
import {
  emptyState,
  type Activity,
  type Command,
  type CommandReply,
  type DesktopState,
  type Progress,
  type TraceStatus,
} from './contracts';
import { BrowserHost, type BrowserCommandFailure } from './browser';
import { paceWait, savedWait, slowDown, type PaceReason, type PaceWait, type SavedWait } from './pace';
import { EngineHost, type EngineOptions, type Mode, type Outcome, type RunOptions } from './engine';
import {
  catalog,
  ClientFault,
  exact,
  object,
  progress,
  safeText,
  username,
  uuid,
  type Catalog,
} from './protocol';
import type { Situation } from '../../../../ui/src/words';
import type { Storage } from './storage';
import type { CaptionDesk, HostSystem } from './system';
import {
  claimWaitMessages,
  claimWaitRecoveryGuidance,
  isClaimWait,
} from './run-presentation';
import { TraceLog, type TraceInput } from './trace';

const active = (state: DesktopState): boolean =>
  ['starting', 'working', 'stopping'].includes(state.run.phase);
const restoredRecoveryPendingMessage = 'Preserved recovery; checking server availability';
const cooldownHours = [8, 16, 24] as const;
const maximumTimerDelay = 2_147_483_647;
const cooldownIdleCheckMs = 30_000;
const cooldownReadRetryMs = 15 * 60_000;
const cooldownReadWindowMs = 8 * 60 * 60_000;
/** Includes the names of the posts that a long run skipped. */
const maximumDesktopState = 131_072;
const paceCheckMs = 60_000;
const slowDownReportMs = 2_000;
/** The engine reached the server and could not read what it said. engine/src/error.rs */
const UNREAD =
  /did not satisfy the required client protocol|did not match its required identity or contract/;
const cooldownElapsed = (): number => process.uptime() * 1000;
const cooldownCancelled = 'Automatic resume cancelled. Your campaign and progress are preserved.';

function recoveryGuidance(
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
        : current.disposition === 'cancelled'
          ? 'This run was cancelled and cannot resume.'
          : 'This preserved run is not ready to resume.';
  const next = canSave
    ? 'Choose Save for later, then select a profile and Start a new run.'
    : savedCount === 256
      ? 'Saved runs is full (256). Keep this checkpoint and review Saved runs before switching profiles.'
      : 'Save for later is unavailable. Refresh status or check Activity before switching profiles.';
  return `${status} ${next}`;
}

type RecoveryTarget = { campaignId: string; jobId: string };
type Cooldown = {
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
type LaunchContext = { automatic: Cooldown } | { cooldown: Cooldown };
type AutomaticPreclaim = { cooldown: Cooldown; browserRequested: boolean };

function failedSummaryFlag(outcome: Outcome, flag: 'preclaim_wait'): boolean {
  return (
    outcome.transportValid &&
    !outcome.stopped &&
    outcome.exitCode === 1 &&
    !outcome.result.ok &&
    Object.keys(outcome.result.summary).length === 1 &&
    outcome.result.summary[flag] === 1
  );
}

const rateLimitFlags = [
  'rate_limited',
  'rate_limit_browser_response',
  'rate_limit_page_notice',
  'rate_limit_photo',
  'rate_limit_server',
] as const;
type RateLimitFlag = (typeof rateLimitFlags)[number];

function rateLimitResult(outcome: Outcome): RateLimitFlag | undefined {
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

function paceResult(outcome: Outcome): PaceWait | null {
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
function isPause(reason: PaceReason | null): boolean {
  return reason === 'pace_limit' || reason === 'pace_rest' || reason === 'app_update';
}

function validRetryTime(value: number | undefined): value is number {
  return value !== undefined && Number.isSafeInteger(value) && value > 0 && value <= 8.64e15;
}

function restrictionEvidence(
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
  account_switch_failed:
    'MuseLens could not clear the Instagram sign-in. You can try switching again.',
  unavailable: 'The required client component is unavailable',
  stale_session: 'The browser document changed; recovery is preserved',
  processing_failed: 'Local image processing could not complete',
};

function situationOf(error: unknown): Situation {
  const code = error instanceof ClientFault ? error.code : '';
  if (code === 'cancelled') return 'paused';
  return code === 'processing_failed' ? 'detector_broken' : 'problem';
}

export function command(value: unknown, captions: HostSystem['captionCommand']): Command {
  const c = object(value),
    type = c['type'];
  if (typeof type !== 'string') throw new ClientFault('protocol');
  if (
    [
      'refresh-profiles',
      'check-connection',
      'start',
      'resume',
      'stop',
      'save-current',
      'switch-instagram-account',
      'open-photo-library',
    ].includes(type)
  )
    exact(c, ['type']);
  else if (type === 'select-profile') {
    exact(c, ['type', 'username']);
    if (!username(c['username'])) throw new ClientFault('configuration');
  } else if (type === 'set-mode') {
    exact(c, ['type', 'mode']);
    if (c['mode'] !== 'one' && c['mode'] !== 'all') throw new ClientFault('protocol');
  } else if (type === 'retry') {
    exact(c, ['type', 'campaignId', 'jobId']);
    if (!uuid(c['campaignId']) || !uuid(c['jobId'])) throw new ClientFault('protocol');
  } else if (type === 'restore') {
    exact(c, ['type', 'campaignId']);
    if (!uuid(c['campaignId'])) throw new ClientFault('protocol');
  } else if (type === 'navigate') {
    exact(c, ['type', 'address']);
    safeText(c['address'], 4096);
  } else if (type === 'preferences') {
    exact(c, ['type', 'changes']);
    const p = object(c['changes']);
    if (
      !Object.keys(p).length ||
      Object.keys(p).some((k) => !['extensiveTracing', 'theme', 'layout', 'motion'].includes(k))
    )
      throw new ClientFault('protocol');
    if (
      (Object.hasOwn(p, 'extensiveTracing') && typeof p['extensiveTracing'] !== 'boolean') ||
      (p['theme'] !== undefined && !['system', 'light', 'dark'].includes(String(p['theme']))) ||
      (p['layout'] !== undefined &&
        !['automatic', 'compact', 'desktop'].includes(String(p['layout']))) ||
      (p['motion'] !== undefined && !['system', 'reduced'].includes(String(p['motion'])))
    )
      throw new ClientFault('protocol');
    for (const k of ['theme', 'layout', 'motion'])
      if (p[k] !== undefined && typeof p[k] !== 'string') throw new ClientFault('protocol');
  } else if (type === 'enroll') {
    exact(c, ['type', 'code', 'name']);
    if (
      typeof c['code'] !== 'string' ||
      !/^[\x21-\x7e]{32,256}$/.test(c['code']) ||
      typeof c['name'] !== 'string' ||
      !/^[A-Za-z0-9][A-Za-z0-9._ -]{0,127}$/.test(c['name'])
    )
      throw new ClientFault('configuration');
  } else {
    const checked = captions(c);
    if (!checked) throw new ClientFault('protocol');
    return checked;
  }
  return c as unknown as Command;
}


export class Controller {
  readonly state = emptyState();
  readonly engine: EngineHost;
  readonly captions: CaptionDesk;
  private readonly traces: TraceLog | null;
  private readonly bootstrap: string;
  private task: Promise<void> | null = null;
  private manual: Promise<unknown> | null = null;
  private nativeDialogOpen = false;
  private nextEvent = 0;
  private emitTimer: ReturnType<typeof setTimeout> | null = null;
  private persistTimer: ReturnType<typeof setTimeout> | null = null;
  private eventStage: Activity['stage'] = 'system';
  private invocation = '';
  private closing = false;
  private cooldown: Cooldown | null = null;
  private automaticPreclaim: AutomaticPreclaim | null = null;
  private cooldownEpoch = 0;
  /** Of the last time the app was open, and for the next. */
  private keptWait: SavedWait | null = null;
  private slowDownTimer: ReturnType<typeof setTimeout> | null = null;
  private catalogRecoverySummary: {
    run: DesktopState['run'];
    phase: DesktopState['run']['phase'];
    message: string;
    updatedAt: string | null;
  } | null = null;
  /** The computer woke. The network and other computers need a moment after it. */
  private readonly woke = (): void => {
    this.engine.woke();
    this.captions.refresh();
  };
  constructor(
    private readonly window: BrowserWindow,
    readonly browser: BrowserHost,
    private readonly system: HostSystem,
    readonly storage: Storage,
    paths: {
      engine: string;
      processor: string;
      resources: string;
    },
    private readonly publish: (state: DesktopState) => void,
    live: Pick<EngineOptions, 'photo' | 'pause'> = {},
    /** The folder of a test: it looks for nothing on this computer by itself. */
    trial = false,
  ) {
    const loaded = storage.load();
    this.bootstrap = loaded.bootstrap;
    this.state.preferences = loaded.settings;
    this.state.selectedProfile = loaded.selectedProfile;
    this.lookForServer();
    nativeTheme.themeSource = loaded.settings.theme;
    let traces: TraceLog | null = null;
    try {
      traces = new TraceLog(
        join(storage.operations, 'tracing'),
        system.files,
        join(paths.resources, 'trace-contract.json'),
        (status) => this.traceChanged(status),
      );
      this.traceChanged(traces.status());
    } catch {
      this.traceUnavailable();
    }
    this.traces = traces;
    void this.configureTracing(loaded.settings.extensiveTracing);
    this.engine = new EngineHost({
      enginePath: paths.engine,
      processorPath: paths.processor,
      resources: paths.resources,
      cwd: paths.resources,
      programs: system.programs,
      browser: async (request, signal) => {
        const preclaim = this.automaticPreclaim;
        if (preclaim) preclaim.browserRequested = true;
        const reply = await browser.handle(request, signal, (facts) => this.browserFailure(facts));
        if (
          preclaim &&
          this.automaticPreclaim === preclaim &&
          request.op === 'begin' &&
          reply === 'ready'
        )
          this.releasePreclaim(preclaim.cooldown);
        return reply;
      },
      ...live,
      paceFacts: () => browser.paceFacts(),
      event: (level, message, news) => this.event(level, message, news),
      claimWait: (reason) => {
        if (!active(this.state) || this.state.run.phase === 'stopping') return;
        if (reason === null) {
          delete this.state.run.claimWait;
          this.event('info', 'Server job claimed. Preparing the browser.', { news: 'begun' });
          return;
        }
        if (this.state.run.claimWait === reason) return;
        this.state.run.claimWait = reason;
        this.state.run.message = claimWaitMessages[reason];
        this.state.run.updatedAt = new Date().toISOString();
        this.event('info', this.state.run.message, { stage: 'campaign', preserveRunMessage: true });
      },
      progress: (p) => this.progress(p),
      processing: (snapshot) => {
        this.state.processing = snapshot;
        this.emit();
      },
      catalog: (c) => this.adoptCatalog(c),
      trace: (frame) => {
        if (!this.state.preferences.extensiveTracing) return;
        try {
          this.traces?.recordNative(frame);
        } catch {
          this.traceUnavailable();
        }
      },
    });
    this.restorePresentation();
    this.captions = system.captionDesk({
      storage,
      engine: paths.engine,
      state: this.state,
      changed: () => {
        if (!this.closing) this.emit();
      },
      trial,
    });
    powerMonitor.on('resume', this.woke);
  }
  private traceChanged(status: TraceStatus): void {
    this.state.tracing = {
      enabled: status.enabled,
      state: status.state,
      storedBytes: status.storedBytes,
      limitBytes: status.limitBytes,
      droppedEvents: status.droppedEvents,
      writtenEvents: status.writtenEvents,
    };
    if (!this.closing) this.emit();
  }
  private traceUnavailable(): void {
    if (
      this.state.tracing.state === 'unavailable' &&
      this.state.tracing.enabled === this.state.preferences.extensiveTracing
    )
      return;
    this.traceChanged({
      ...this.state.tracing,
      enabled: this.state.preferences.extensiveTracing,
      state: 'unavailable',
    });
  }
  private async traceOperation(work: () => Promise<unknown>): Promise<boolean> {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([
        work(),
        new Promise<never>((_resolve, reject) => {
          timer = setTimeout(() => reject(new Error('Diagnostic operation deadline')), 1500);
        }),
      ]);
      return true;
    } catch {
      this.traceUnavailable();
      return false;
    } finally {
      if (timer) clearTimeout(timer);
    }
  }
  private async configureTracing(enabled: boolean): Promise<boolean> {
    if (!this.traces) {
      this.traceUnavailable();
      return false;
    }
    const completed = await this.traceOperation(async () => {
      await this.traces!.setEnabled(enabled);
      this.traceChanged(this.traces!.status());
    });
    return completed && this.state.tracing.state !== 'unavailable';
  }
  /** Who ended the work. The engine only learns that it has to stop, so it is told here, always. */
  private ending(reason: 'operator_requested' | 'browser_used' | 'app_closing' | 'app_update'): void {
    if (!this.engine.busy) return;
    this.event('info', `The work ends: ${reason}`, { stage: 'system', preserveRunMessage: true });
    // The trace has no word for it.
    if (reason === 'app_update') return;
    this.trace({
      v: 1,
      type: 'trace',
      stage: 'lifecycle',
      event: 'decision',
      level: 'warning',
      context: {},
      facts: { kind: 'stopped', reason },
    });
  }
  private stopEngine(reason: 'operator_requested' | 'browser_used' | 'app_closing'): Promise<void> {
    this.ending(reason);
    return this.engine.stop();
  }
  trace(input: TraceInput): void {
    if (!this.state.preferences.extensiveTracing) return;
    try {
      this.traces?.recordHost(input);
    } catch {
      this.traceUnavailable();
    }
  }
  /** Whether this computer finds the way to Instagram. */
  online(): Promise<boolean> {
    return this.browser.online();
  }
  get busy(): boolean {
    return this.task !== null || this.manual !== null || this.engine.busy;
  }
  async initialize(): Promise<void> {
    this.state.initialized = true;
    this.emit();
    if (this.state.connection.bootstrapSelected) {
      const cooldown = this.restoreWait();
      this.launch('profiles', {}, cooldown ? { cooldown } : undefined);
    }
    else {
      this.state.connection.phase = 'unknown';
      this.state.connection.message = 'Connect this computer in Settings';
      this.emit();
    }
  }
  /** A page answered with 429 outside of a run. The server should know before the next one. */
  slowedDown(): void {
    if (this.closing) return;
    // The engine finds it there later, also when the app is closed now.
    this.schedulePersist();
    if (this.slowDownTimer) return;
    this.slowDownTimer = setTimeout(() => {
      this.slowDownTimer = null;
      // A run tells it with its own next question.
      if (this.closing || active(this.state)) return;
      if (this.busy) {
        this.slowedDown();
        return;
      }
      if (this.state.connection.phase !== 'ready') return;
      // During a wait it makes the wait longer and uses up no resume.
      const cooldown = this.cooldown;
      if (cooldown?.timer) clearTimeout(cooldown.timer);
      if (cooldown) cooldown.timer = null;
      this.launch('profiles', {}, cooldown ? { cooldown } : undefined);
    }, slowDownReportMs);
  }
  browserChanged(patch: Partial<DesktopState['browser']>): void {
    Object.assign(this.state.browser, patch);
    this.emit();
  }
  presentation(): void {
    this.browserChanged({
      minimized: this.window.isMinimized(),
      maximized: this.window.isMaximized(),
      background: !this.window.isFocused(),
    });
  }
  private emit(): void {
    if (this.emitTimer) return;
    this.emitTimer = setTimeout(() => {
      this.emitTimer = null;
      this.state.revision++;
      try {
        this.publish(structuredClone(this.state));
      } catch {
        // A failed renderer publication cannot change owned work or trace storage.
      }
    }, 35);
  }
  private retainNavigationFailure(facts: BrowserCommandFailure): void {
    if (facts.reason !== 'navigation_incomplete') return;
    try {
      const flag = (value: unknown): boolean | null => (typeof value === 'boolean' ? value : null);
      const number = (
        value: unknown,
        minimum = 0,
        maximum = Number.MAX_SAFE_INTEGER,
      ): number | null =>
        typeof value === 'number' &&
        Number.isSafeInteger(value) &&
        value >= minimum &&
        value <= maximum
          ? value
          : null;
      const network = facts.network;
      // Retain only the existing pre-fuse predicates, never the input object or error.
      // Later load rejections must not replace this richer interruption snapshot.
      this.system.files.write(
        join(this.storage.operations, 'last-browser-failure.json'),
        {
          format: 1,
          capturedAt: new Date().toISOString(),
          reason: 'navigation_incomplete',
          op: 'navigate',
          requestId: number(facts.requestId, 1),
          generation: number(facts.generation),
          invocation: number(facts.invocation),
          document: number(facts.document),
          documentChanged: flag(facts.documentChanged),
          contentsDestroyed: flag(facts.contentsDestroyed),
          frameDestroyed: flag(facts.frameDestroyed),
          frameDetached: flag(facts.frameDetached),
          loading: flag(facts.loading),
          nativeError: number(facts.nativeError, -2_147_483_648, 2_147_483_647),
          navigationStarted: flag(facts.navigationStarted),
          conflictingStart: flag(facts.conflictingStart),
          commitObserved: flag(facts.commitObserved),
          commitAdmitted: flag(facts.commitAdmitted),
          loadSettled: flag(facts.loadSettled),
          urlEmpty: flag(facts.urlEmpty),
          requestedRouteMatch: flag(facts.requestedRouteMatch),
          frameLive: flag(facts.frameLive),
          frameUrlEmpty: flag(facts.frameUrlEmpty),
          frameRequestedRouteMatch: flag(facts.frameRequestedRouteMatch),
          httpStatus: number(facts.httpStatus, 100, 599),
          requestedRouteKind: ['profile', 'post', 'other'].includes(facts.requestedRouteKind)
            ? facts.requestedRouteKind
            : null,
          network:
            network !== null && typeof network === 'object' && !Array.isArray(network)
              ? {
                  enableReady: flag(network.enableReady),
                  enableReadyAtWatch: flag(network.enableReadyAtWatch),
                  ambiguous: flag(network.ambiguous),
                  requestObserved: flag(network.requestObserved),
                  responseObserved: flag(network.responseObserved),
                  extraInfoObserved: flag(network.extraInfoObserved),
                  frameCommitObserved: flag(network.frameCommitObserved),
                  loadingFailedObserved: flag(network.loadingFailedObserved),
                }
              : null,
        },
        4096,
      );
    } catch {
      this.event('warning', 'Browser failure evidence could not be preserved.', {
        stage: 'browser',
        preserveRunMessage: true,
      });
    }
  }
  private browserFailure(facts: BrowserCommandFailure): void {
    this.retainNavigationFailure(facts);
    const pending =
      facts.reason === 'load_pending_at_stop'
        ? `pending=true; url_empty=${facts.urlEmpty ?? 'unknown'}; requested_route_match=${facts.requestedRouteMatch ?? 'unknown'}; `
        : '';
    const navigation =
      facts.reason === 'navigation_incomplete'
        ? `navigation_started=${facts.navigationStarted}; conflicting_start=${facts.conflictingStart}; ` +
          `commit_observed=${facts.commitObserved}; commit_admitted=${facts.commitAdmitted}; load_settled=${facts.loadSettled}; ` +
          `url_empty=${facts.urlEmpty ?? 'unknown'}; requested_route_match=${facts.requestedRouteMatch ?? 'unknown'}; ` +
          `frame_live=${facts.frameLive ?? 'unknown'}; frame_url_empty=${facts.frameUrlEmpty ?? 'unknown'}; ` +
          `frame_requested_route_match=${facts.frameRequestedRouteMatch ?? 'unknown'}; http_status=${facts.httpStatus ?? 'unknown'}; ` +
          `requested_route_kind=${facts.requestedRouteKind}; observer_enable_ready=${facts.network?.enableReady ?? 'unknown'}; ` +
          `observer_ready_at_watch=${facts.network?.enableReadyAtWatch ?? 'unknown'}; observer_ambiguous=${facts.network?.ambiguous ?? 'unknown'}; ` +
          `observed_document_request=${facts.network?.requestObserved ?? 'unknown'}; observed_document_response=${facts.network?.responseObserved ?? 'unknown'}; ` +
          `observed_extra_info=${facts.network?.extraInfoObserved ?? 'unknown'}; observed_frame_commit=${facts.network?.frameCommitObserved ?? 'unknown'}; ` +
          `observed_loading_failure=${facts.network?.loadingFailedObserved ?? 'unknown'}; `
        : '';
    const message =
      `Browser failure: host_${facts.op}; reason=${facts.reason}; request=${facts.requestId}; ` +
      `generation=${facts.generation}; invocation=${facts.invocation}; document=${facts.document}; ` +
      `document_changed=${facts.documentChanged}; contents_destroyed=${facts.contentsDestroyed}; ` +
      `frame_destroyed=${facts.frameDestroyed ?? 'unknown'}; frame_detached=${facts.frameDetached ?? 'unknown'}; ` +
      `loading=${facts.loading ?? 'unknown'}; ${pending}${navigation}native_error=${facts.nativeError ?? 'unknown'}.`;
    this.event('warning', message, { stage: 'browser', preserveRunMessage: true });
  }
  private stands(what: { situation?: Situation }, situation: Situation | undefined): void {
    if (situation) what.situation = situation;
    else delete what.situation;
  }
  private event(
    level: Activity['level'],
    message: string,
    context: Partial<Pick<Activity, 'stage' | 'news' | 'count' | 'situation'>> & {
      preserveRunMessage?: boolean;
    } = {},
  ): void {
    const { preserveRunMessage, stage = this.eventStage, ...told } = context;
    const now = new Date().toISOString();
    this.state.activity.push({
      id: ++this.nextEvent,
      at: now,
      level,
      stage,
      message,
      ...told,
    });
    this.state.activity = this.state.activity.slice(-500);
    if (active(this.state) && !isClaimWait(this.state.run) && !preserveRunMessage) {
      this.state.run.message = message;
      this.stands(this.state.run, told.news === 'review_asked' ? 'check_screen' : undefined);
      this.state.run.updatedAt = now;
    }
    this.emit();
  }
  private progress(p: Progress): void {
    this.state.run.progress = p;
    this.state.run.updatedAt = new Date().toISOString();
    this.state.run.phase = this.state.run.phase === 'stopping' ? 'stopping' : 'working';
    this.eventStage =
      p.phase === 'analysis'
        ? 'analysis'
        : p.phase === 'download'
          ? 'download'
          : p.phase === 'upload'
            ? 'upload'
            : p.phase === 'verification'
              ? 'verification'
              : 'campaign';
    this.emit();
    this.schedulePersist();
  }
  private adoptCatalog(c: Catalog): void {
    const previous = this.state.recovery.current;
    this.state.profiles = [...c.profiles].sort((a, b) => a.username.localeCompare(b.username));
    this.state.recovery = { current: c.recovery, saved: c.saved_runs, canSave: c.can_save_current };
    const cooldown = this.cooldown;
    if (cooldown?.target) {
      if (c.cooldown_readiness === 'blocked' || !this.matchesCooldown(c.recovery, cooldown))
        this.notAlone(cooldown);
      else if (c.cooldown_readiness === 'ready' && !this.expireReadiness(cooldown))
        cooldown.readinessDeadline = null;
    }
    if (c.recovery) {
      this.state.mode = c.recovery.profile_username === null ? 'all' : 'one';
      if (c.recovery.profile_username) this.state.selectedProfile = c.recovery.profile_username;
      const summary = this.catalogRecoverySummary;
      const ownsSummary =
        summary !== null &&
        summary.run === this.state.run &&
        summary.phase === this.state.run.phase &&
        summary.message === this.state.run.message &&
        summary.updatedAt === this.state.run.updatedAt;
      if (
        this.state.run.phase === 'idle' ||
        (this.state.run.phase === 'paused' &&
          this.state.run.message === restoredRecoveryPendingMessage) ||
        ownsSummary
      ) {
        this.state.run.phase =
          c.recovery.disposition === 'resumable' ? 'paused' : 'needs_attention';
        this.state.run.message = recoveryGuidance(
          c.recovery,
          c.can_save_current,
          c.saved_runs.length,
        );
        this.stands(
          this.state.run,
          c.recovery.disposition === 'cancelled' ? 'cancelled' : undefined,
        );
        this.catalogRecoverySummary = {
          run: this.state.run,
          phase: this.state.run.phase,
          message: this.state.run.message,
          updatedAt: this.state.run.updatedAt,
        };
      } else this.catalogRecoverySummary = null;
    } else {
      this.catalogRecoverySummary = null;
      if (!this.state.profiles.some((p) => p.username === this.state.selectedProfile))
        this.state.selectedProfile = '';
      if (previous && !active(this.state) && this.state.run.phase !== 'completed')
        this.state.run = {
          phase: 'idle',
          message: 'Choose a server profile to begin',
          startedAt: null,
          updatedAt: null,
          progress: null,
        };
    }
    this.emit();
    this.schedulePersist();
  }
  private savePreferences(): void {
    try {
      this.storage.save({
        settings: this.state.preferences,
        selectedProfile: this.state.selectedProfile,
        bootstrap: this.bootstrap,
      });
      this.state.storageWarning = false;
    } catch {
      this.state.storageWarning = true;
    }
    this.emit();
  }
  private restorePresentation(): void {
    try {
      const input = this.system.files.read(join(this.storage.operations, 'desktop-state.json'), maximumDesktopState);
      if (input === null) return;
      const s = object(input);
      if (s['format'] !== 1) return;
      this.browser.lastSlowDown = slowDown(s['slowDown']);
      const recovered = catalog({
        v: 1,
        type: 'profiles',
        profiles: [],
        recovery: s['current'],
        saved_runs: s['saved'],
        can_save_current: false,
        cooldown_readiness: 'blocked',
      });
      this.state.recovery = {
        current: recovered.recovery
          ? { ...recovered.recovery, disposition: 'needs_attention' }
          : null,
        saved: recovered.saved_runs.map((r) => ({ ...r, disposition: 'needs_attention' })),
        canSave: false,
      };
      if (recovered.recovery) {
        this.state.mode = recovered.recovery.profile_username === null ? 'all' : 'one';
        if (recovered.recovery.profile_username !== null)
          this.state.selectedProfile = recovered.recovery.profile_username;
        this.state.run.phase = 'paused';
        this.state.run.message = restoredRecoveryPendingMessage;
      }
      const wait = savedWait(s['wait']);
      // Closed before the first look at a new run, the next look finds its job.
      if (
        wait &&
        (wait.target === null ||
          (recovered.recovery?.campaign_id === wait.target.campaignId &&
            recovered.recovery.job_id === wait.target.jobId &&
            recovered.recovery.profile_username === wait.profile))
      )
        this.keptWait = wait;
      if (
        s['progress'] !== null &&
        typeof s['progressCampaignId'] === 'string' &&
        s['progressCampaignId'] === recovered.recovery?.campaign_id
      ) {
        this.state.run.progress = progress(s['progress']);
      }
    } catch {
      this.state.storageWarning = true;
    }
  }
  private schedulePersist(): void {
    if (this.persistTimer) return;
    this.persistTimer = setTimeout(() => {
      this.persistTimer = null;
      this.persist();
    }, 1500);
  }
  private persist(): void {
    try {
      this.system.files.write(
        join(this.storage.operations, 'desktop-state.json'),
        {
          format: 1,
          timestamp: new Date().toISOString(),
          current: this.state.recovery.current,
          saved: this.state.recovery.saved,
          progress: this.state.run.progress,
          progressCampaignId: this.state.recovery.current?.campaign_id ?? null,
          phase: this.state.run.phase,
          wait: this.waitToKeep(),
          slowDown: this.browser.lastSlowDown ?? null,
        },
        maximumDesktopState,
      );
      this.state.storageWarning = false;
    } catch {
      this.state.storageWarning = true;
    }
    this.emit();
  }
  /** Quit does not end a wait, unlike Stop and everything else that the owner does. */
  private waitToKeep(): SavedWait | null {
    const cooldown = this.cooldown ?? this.automaticPreclaim?.cooldown;
    if (!cooldown) return this.keptWait;
    const { dueAt, attempts, reason, profile, message, target } = cooldown;
    return { dueAt, attempts, reason, profile, message, target };
  }
  private restoreWait(): Cooldown | null {
    const wait = this.keptWait;
    this.keptWait = null;
    if (!wait) return null;
    const cooldown: Cooldown = {
      dueAt: wait.dueAt,
      dueElapsed: cooldownElapsed() + Math.max(0, wait.dueAt - Date.now()),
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
    return this.armCooldown(cooldown) ? cooldown : null;
  }
  private profileOf(input: RunOptions): string | null {
    const current = this.state.recovery.current;
    return input.profile ?? (input.expectedCampaignId ? (current?.profile_username ?? null) : null);
  }
  /** The server says how long. After a 429 only a run of one profile goes on by itself. */
  private preparePaceWait(
    input: RunOptions,
    attempts: number,
    wait: PaceWait,
    message: string,
  ): Cooldown | null {
    if (wait.seconds === null) return null;
    if (!isPause(wait.reason) && this.profileOf(input) === null) return null;
    return this.scheduleResume(input, attempts, wait.reason, wait.seconds * 1000, message);
  }
  private prepareCooldown(
    input: RunOptions,
    attempts: number,
    evidence: string,
    retryAfterAt?: number,
  ): Cooldown | null {
    const hours = cooldownHours[attempts];
    if (this.profileOf(input) === null || hours === undefined) return null;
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
    return this.scheduleResume(input, attempts, null, dueAt - now, message);
  }
  private scheduleResume(
    input: RunOptions,
    attempts: number,
    reason: PaceReason | null,
    delay: number,
    message: string,
  ): Cooldown | null {
    const current = this.state.recovery.current;
    const profile = this.profileOf(input);
    const knownJob =
      input.expectedJobId ??
      (input.campaignId &&
      current?.campaign_id === input.campaignId &&
      current.profile_username === profile
        ? current.job_id
        : null);
    const cooldown: Cooldown = {
      dueAt: Date.now() + delay,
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
    return this.armCooldown(cooldown) ? cooldown : null;
  }
  private armCooldown(cooldown: Cooldown): boolean {
    if (this.cooldown || this.automaticPreclaim || !this.watchCooldownBrowser(cooldown))
      return false;
    this.cooldown = cooldown;
    return true;
  }
  private watchCooldownBrowser(cooldown: Cooldown): boolean {
    if (this.closing || this.browser.quarantined || this.window.isDestroyed()) return false;
    const contents = this.browser.contents;
    if (contents.isDestroyed()) return false;
    const interrupt = (): void => {
      // The browser is only used, and a pause has no reason to end the run for that.
      if (isPause(cooldown.reason) && !contents.isDestroyed()) return;
      if (this.cooldown === cooldown) this.clearCooldown(cooldownCancelled);
      else if (this.automaticPreclaim?.cooldown === cooldown) {
        this.clearCooldown(cooldownCancelled);
        void this.stopEngine('browser_used');
      }
    };
    const onInput = (_event: unknown, event: InputEvent): void => {
      if (
        ['keyDown', 'rawKeyDown', 'mouseDown', 'mouseWheel', 'gestureScrollBegin'].includes(
          event.type,
        )
      )
        interrupt();
    };
    contents.on('input-event', onInput);
    contents.once('destroyed', interrupt);
    cooldown.detachBrowser = () => {
      contents.removeListener('input-event', onInput);
      contents.removeListener('destroyed', interrupt);
    };
    return true;
  }
  private releasePreclaim(expected?: Cooldown): void {
    const preclaim = this.automaticPreclaim;
    if (!preclaim || (expected && expected !== preclaim.cooldown)) return;
    this.automaticPreclaim = null;
    preclaim.cooldown.detachBrowser?.();
    preclaim.cooldown.detachBrowser = null;
  }
  /** The work cannot go on by itself. The first time that is seen, the run ends as it did. */
  private notAlone(cooldown: Cooldown): void {
    if (cooldown.ended) this.state.run.phase = cooldown.ended;
    this.clearCooldown(cooldownCancelled);
  }
  private clearCooldown(message?: string): void {
    this.cooldownEpoch++;
    this.releasePreclaim();
    const cooldown = this.cooldown;
    if (!cooldown) return;
    this.cooldown = null;
    if (cooldown.timer !== null) clearTimeout(cooldown.timer);
    cooldown.timer = null;
    cooldown.detachBrowser?.();
    cooldown.detachBrowser = null;
    delete this.state.run.retryAt;
    delete this.state.run.waitReason;
    if (message) {
      this.state.run.message = message;
      this.stands(this.state.run, undefined);
    }
    // Over also for the next time the app opens.
    this.persist();
    this.emit();
  }
  private matchesCooldown(current: Catalog['recovery'], cooldown: Cooldown): boolean {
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
    this.state.run.phase = 'needs_attention';
    this.clearCooldown(
      'Automatic resume could not verify the preserved job. Check the connection or pending processing, then choose Resume.',
    );
    return true;
  }
  /** The monotonic clock may stand still during sleep. The server checks an early resume. */
  private cooldownRemaining(cooldown: Cooldown): number {
    const remaining = cooldown.dueElapsed - cooldownElapsed();
    return cooldown.reason === null
      ? remaining
      : Math.min(remaining, cooldown.dueAt - Date.now());
  }
  private waitForCooldown(cooldown: Cooldown, delay: number): void {
    if (this.expireReadiness(cooldown)) return;
    const slices = cooldown.reason !== null && delay > paceCheckMs;
    cooldown.timer = setTimeout(
      () => {
        cooldown.timer = null;
        if (this.cooldown !== cooldown || this.closing) return;
        if (slices) {
          this.waitForCooldown(
            cooldown,
            cooldown.readinessDeadline === null
              ? Math.max(this.cooldownRemaining(cooldown), 0)
              : delay - paceCheckMs,
          );
          return;
        }
        if (this.browser.quarantined || this.window.isDestroyed()) {
          this.clearCooldown(cooldownCancelled);
          return;
        }
        if (this.expireReadiness(cooldown)) return;
        if (this.busy || this.browserHasFocus()) {
          this.waitForCooldown(cooldown, cooldownIdleCheckMs);
          return;
        }
        this.launch('profiles', {}, { cooldown });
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
    const contents = this.browser.contents;
    return this.window.isFocused() && !contents.isDestroyed() && contents.isFocused();
  }
  private verifyCooldown(cooldown: Cooldown, catalog: Catalog | null): void {
    if (this.cooldown !== cooldown || this.closing) return;
    const current = catalog?.recovery;
    if (
      !catalog ||
      !current ||
      !current.job_id ||
      catalog.cooldown_readiness === 'blocked' ||
      !this.matchesCooldown(current, cooldown)
    ) {
      this.notAlone(cooldown);
      return;
    }
    delete cooldown.ended;
    // A temporary local projection only narrows the identity for later reads.
    // An authenticated ready result is still mandatory at the deadline.
    cooldown.target ??= { campaignId: current.campaign_id, jobId: current.job_id };
    this.persist();
    if (this.expireReadiness(cooldown)) return;
    if (catalog.cooldown_readiness !== 'ready') {
      this.waitForReadiness(cooldown);
      return;
    }
    cooldown.readinessDeadline = null;
    const remaining = this.cooldownRemaining(cooldown);
    if (remaining > 0) {
      this.showCooldown(cooldown, cooldown.message);
      this.waitForCooldown(cooldown, remaining);
      return;
    }
    if (this.window.isDestroyed() || this.browser.quarantined) {
      this.clearCooldown(cooldownCancelled);
      return;
    }
    if (this.browserHasFocus()) {
      this.waitForCooldown(cooldown, cooldownIdleCheckMs);
      return;
    }
    try {
      this.start(true, cooldown);
    } catch {
      this.clearCooldown(cooldownCancelled);
    }
  }
  private showCooldown(cooldown: Cooldown, message: string): void {
    this.state.run.phase = 'paused';
    this.state.run.message = message;
    this.stands(this.state.run, undefined);
    this.state.run.retryAt = new Date(cooldown.dueAt).toISOString();
    if (cooldown.reason) this.state.run.waitReason = cooldown.reason;
    else delete this.state.run.waitReason;
    this.emit();
  }
  private waitForReadiness(cooldown: Cooldown): void {
    cooldown.readinessDeadline ??=
      Math.max(cooldown.dueElapsed, cooldownElapsed()) + cooldownReadWindowMs;
    if (this.expireReadiness(cooldown)) return;
    this.showCooldown(
      cooldown,
      `${cooldown.message} MuseLens is checking the preserved checkpoint before resuming.`,
    );
    const remaining = this.cooldownRemaining(cooldown);
    this.waitForCooldown(
      cooldown,
      remaining > 0 ? Math.min(remaining, cooldownReadRetryMs) : cooldownReadRetryMs,
    );
  }
  private launch(mode: Mode, input: RunOptions = {}, context?: LaunchContext): void {
    if (this.busy) throw new ClientFault('busy');
    const running = mode === 'run' || mode === 'retry';
    const invocation = randomUUID();
    const cooldownEpoch = this.cooldownEpoch;
    const automatic = context && 'automatic' in context ? context.automatic : null;
    const preservedRun = this.state.run;
    this.invocation = invocation;
    if (running) {
      this.browser.beginInvocation();
      this.state.processing = null;
      this.state.run = {
        phase: 'starting',
        message:
          mode === 'retry'
            ? 'Starting a verified retry; previous work remains preserved'
            : 'Preparing the preserved campaign and browser',
        startedAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
        progress: automatic ? preservedRun.progress : null,
      };
    }
    if (['profiles', 'check', 'enroll'].includes(mode)) {
      this.state.connection.phase = mode === 'enroll' ? 'enrolling' : 'checking';
      this.state.connection.message =
        mode === 'enroll' ? 'Enrolling this computer' : 'Checking server and recovery';
    }
    this.eventStage = running
      ? 'campaign'
      : mode === 'save-run' || mode === 'restore-run'
        ? 'recovery'
        : 'connection';
    this.emit();
    this.task = (async () => {
      let refresh = false;
      let pendingCooldown: Cooldown | null = null;
      let verifiedCatalog: Catalog | null = null;
      try {
        if (running) this.captions.refresh();
        const outcome = await this.engine.run(mode, this.bootstrap, input);
        if (this.invocation !== invocation) return;
        const limit = running ? rateLimitResult(outcome) : undefined;
        const pace = running ? paceResult(outcome) : null;
        if (running) {
          const response =
            limit === 'rate_limit_browser_response' ? this.browser.rateLimitResponse() : null;
          await this.browser.endInvocation();
          const preclaim = this.automaticPreclaim;
          const beforeBrowserBegin =
            preclaim !== null && preclaim.cooldown === automatic && !preclaim.browserRequested;
          if (automatic) this.releasePreclaim(automatic);
          this.state.run.phase = outcome.result.ok
            ? 'completed'
            : outcome.stopped
              ? 'paused'
              : 'needs_attention';
          const blocker = this.state.run.claimWait;
          this.state.run.message =
            blocker && outcome.transportValid && !outcome.result.ok && !outcome.stopped
              ? claimWaitMessages[blocker]
              : outcome.result.message;
          delete this.state.run.claimWait;
          this.stands(this.state.run, outcome.result.situation);
          this.state.run.updatedAt = new Date().toISOString();
          refresh = true;
          if (limit) {
            const evidence = restrictionEvidence(limit, response);
            this.state.run.message =
              limit === 'rate_limit_server' || pace?.reason === 'pace_stopped'
                ? `${evidence} ${outcome.result.message}`
                : evidence;
          }
          if (pace) {
            const attempts = automatic ? automatic.attempts : 0;
            if (cooldownEpoch === this.cooldownEpoch)
              pendingCooldown = this.preparePaceWait(
                input,
                attempts,
                pace,
                this.state.run.message,
              );
            if (!pendingCooldown && pace.seconds !== null)
              this.state.run.message += ` Resume is possible after ${new Date(
                Date.now() + pace.seconds * 1000,
              ).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}.`;
          } else if (
            cooldownEpoch === this.cooldownEpoch &&
            limit &&
            limit !== 'rate_limit_server' &&
            limit !== 'rate_limited'
          ) {
            const attempts = automatic ? automatic.attempts + 1 : 0;
            const retryTime =
              limit === 'rate_limit_photo'
                ? outcome.result.summary['retry_after_at_ms']
                : response?.source === 'network'
                  ? response.retryAfterAt
                  : undefined;
            pendingCooldown = this.prepareCooldown(
              input,
              attempts,
              this.state.run.message,
              retryTime,
            );
            if (attempts >= cooldownHours.length) {
              this.state.run.message += ' Automatic resume ended. Your progress is preserved.';
              this.stands(this.state.run, 'gave_up');
            }
          } else if (
            cooldownEpoch === this.cooldownEpoch &&
            automatic &&
            beforeBrowserBegin &&
            failedSummaryFlag(outcome, 'preclaim_wait') &&
            this.matchesCooldown(this.state.recovery.current, automatic) &&
            this.armCooldown(automatic)
          ) {
            // Native has proved this attempt stopped before any claim or outbox mutation.
            // Recheck the same attempt without retaining a listener during active work.
            this.state.run = preservedRun;
            refresh = false;
            this.waitForReadiness(automatic);
          }
        } else if (['profiles', 'check', 'enroll'].includes(mode)) {
          this.state.connection.phase = outcome.result.ok ? 'ready' : 'error';
          this.state.connection.message = outcome.result.message;
          this.stands(
            this.state.connection,
            !outcome.result.ok &&
              !outcome.stopped &&
              (!outcome.transportValid || UNREAD.test(outcome.result.message))
              ? 'server_unread'
              : outcome.result.situation,
          );
          this.lookForServer();
          refresh = outcome.result.ok && (mode === 'enroll' || mode === 'check');
          if (
            mode === 'profiles' &&
            outcome.transportValid &&
            !outcome.stopped &&
            ((outcome.exitCode === 0 && outcome.result.ok) ||
              (outcome.exitCode === 1 &&
                !outcome.result.ok &&
                Object.keys(outcome.result.summary).length === 0 &&
                outcome.catalog?.cooldown_readiness === 'temporarily_unverified'))
          )
            verifiedCatalog = outcome.catalog;
        } else {
          refresh = outcome.result.ok;
          this.state.run.message = outcome.result.message;
        }
        // The rest is told with the end, or the owner would be called for nothing. It is still
        // checked, and only a work that cannot go on by itself needs them.
        if (pendingCooldown && this.cooldown === pendingCooldown) {
          pendingCooldown.ended = this.state.run.phase;
          this.state.run.phase = 'paused';
          this.state.run.retryAt = new Date(pendingCooldown.dueAt).toISOString();
          if (pendingCooldown.reason) this.state.run.waitReason = pendingCooldown.reason;
          else delete this.state.run.waitReason;
        }
        if (limit || pace) {
          const level = pace && isPause(pace.reason) ? 'info' : 'warning';
          // Instagram asked for a break. It was to go on by itself, and does not.
          const refused = limit ? limit !== 'rate_limit_server' : pace?.reason === 'pace_slow_down';
          if (!pendingCooldown && refused && this.state.run.situation !== 'gave_up')
            this.stands(this.state.run, 'rate_limit_stopped');
          const situation = pendingCooldown
            ? (outcome.result.situation ?? 'too_many_requests')
            : this.state.run.situation;
          this.event(level, pendingCooldown?.message ?? this.state.run.message, {
            ...(situation ? { situation } : {}),
            stage: limit === 'rate_limit_server' ? 'connection' : 'campaign',
            preserveRunMessage: true,
          });
        } else {
          this.event(
            outcome.result.ok ? 'info' : outcome.stopped ? 'info' : 'warning',
            outcome.result.message,
            outcome.result.situation ? { situation: outcome.result.situation } : {},
          );
        }
      } catch (error: unknown) {
        if (running) {
          await this.browser.endInvocation();
          this.state.run.phase = 'needs_attention';
          this.state.run.message = this.message(error);
          this.stands(this.state.run, situationOf(error));
          this.state.run.updatedAt = new Date().toISOString();
        } else if (['profiles', 'check', 'enroll'].includes(mode)) {
          this.state.connection.phase = 'error';
          this.state.connection.message = this.message(error);
          this.stands(this.state.connection, situationOf(error));
        }
        this.event('error', this.message(error), { situation: situationOf(error) });
      } finally {
        if (automatic) this.releasePreclaim(automatic);
        if (this.invocation === invocation) {
          this.task = null;
          this.emit();
          this.persist();
          if (!this.closing) {
            if (context && 'cooldown' in context)
              this.verifyCooldown(context.cooldown, verifiedCatalog);
            else if (pendingCooldown && this.cooldown === pendingCooldown)
              this.launch('profiles', {}, { cooldown: pendingCooldown });
            else if (refresh) this.launch('profiles');
          }
        }
      }
    })();
  }
  private message(error: unknown): string {
    if (error instanceof ClientFault && error.code === 'busy') {
      if (this.manual !== null && !this.nativeDialogOpen)
        return 'Wait for the current browser operation to settle';
      if (this.state.run.phase === 'stopping')
        return 'Wait for the current run to stop; recovery is preserved';
      if (isClaimWait(this.state.run) && this.state.run.claimWait === 'browser_busy')
        return `${claimWaitRecoveryGuidance} Open Manage queue to review server jobs.`;
      if (isClaimWait(this.state.run))
        return 'MuseLens is waiting for this job. Choose Stop run to leave its checkpoint paused.';
      if (active(this.state))
        return 'A campaign is running. Stop and preserve it before another action.';
    }
    return error instanceof ClientFault
      ? (messages[error.code] ?? 'The operation could not complete; recovery is preserved')
      : 'The operation could not complete; recovery is preserved';
  }
  private available(): void {
    if (this.busy) throw new ClientFault('busy');
    if (this.browser.quarantined) throw new ClientFault('browser_quarantined');
  }
  private connected(): void {
    if (this.state.connection.phase !== 'ready') throw new ClientFault('configuration');
  }
  private start(resume: boolean, automatic?: Cooldown): void {
    this.available();
    this.connected();
    const current = this.state.recovery.current;
    if (resume) {
      if (!current || current.disposition !== 'resumable') throw new ClientFault('configuration');
      const options: RunOptions = {
        campaignId: current.campaign_id,
      };
      if (current.profile_username) options.profile = current.profile_username;
      if (automatic) {
        const target = automatic.target;
        if (
          this.cooldown !== automatic ||
          !target ||
          current.campaign_id !== target.campaignId ||
          current.job_id !== target.jobId
        )
          throw new ClientFault('configuration');
        options.expectedJobId = target.jobId;
        this.clearCooldown();
        if (!this.watchCooldownBrowser(automatic)) throw new ClientFault('unavailable');
        this.automaticPreclaim = { cooldown: automatic, browserRequested: false };
        try {
          this.launch('run', options, { automatic });
        } catch (error: unknown) {
          this.releasePreclaim(automatic);
          throw error;
        }
      } else this.launch('run', options);
    } else {
      if (current) throw new ClientFault('configuration');
      const options: RunOptions = {};
      if (this.state.mode === 'one') {
        if (!this.state.profiles.some((p) => p.username === this.state.selectedProfile))
          throw new ClientFault('configuration');
        options.profile = this.state.selectedProfile;
      }
      this.launch('run', options);
    }
  }
  /** `confirmed` when the owner agreed to it before, never from what a page sent. */
  async execute(input: unknown, confirmed = false): Promise<CommandReply> {
    try {
      if (this.closing) throw new ClientFault('cancelled');
      const c = command(input, this.system.captionCommand);
      if (c.type === 'stop') {
        const waiting = this.cooldown !== null;
        this.clearCooldown(cooldownCancelled);
        // Looking at the profiles is nothing to stop, and it would seem to have failed.
        const running = active(this.state) && this.engine.busy;
        if (running) {
          this.state.run.phase = 'stopping';
          this.emit();
          void this.stopEngine('operator_requested');
        }
        return {
          ok: true,
          message: waiting
            ? cooldownCancelled
            : running
              ? 'Settling owned work; recovery is preserved'
              : 'No campaign is running',
        };
      }
      switch (c.type) {
        case 'auto-captions':
        case 'caption-status':
        case 'caption-choice':
        case 'caption-routing':
        case 'caption-recheck':
        case 'caption-model':
          return await this.captions.execute(c);
      }
      if (c.type === 'preferences') {
        this.state.preferences = { ...this.state.preferences, ...c.changes };
        nativeTheme.themeSource = this.state.preferences.theme;
        this.savePreferences();
        const tracingReady =
          c.changes.extensiveTracing === undefined ||
          (await this.configureTracing(c.changes.extensiveTracing));
        return {
          ok: !this.state.storageWarning && tracingReady,
          message: this.state.storageWarning
            ? 'Settings could not be saved'
            : tracingReady
              ? 'Settings saved'
              : 'Settings saved; diagnostic capture is unavailable',
        };
      }
      if (c.type === 'open-photo-library') {
        await shell.openExternal(new URL('/photos', this.server()).href);
        return { ok: true, message: 'Photo library opened. Sign in to Administration if prompted.' };
      }
      if (c.type === 'resume' && this.cooldown)
        return {
          ok: false,
          message:
            this.cooldown.reason === null
              ? 'Instagram cooldown is active. Wait or cancel automatic resume.'
              : 'The shared pace asks to wait. Wait or cancel automatic resume.',
        };
      this.available();
      switch (c.type) {
        case 'refresh-profiles':
          this.launch('profiles');
          break;
        case 'check-connection':
          this.launch('check');
          break;
        case 'start':
          this.start(false);
          break;
        case 'resume':
          this.start(true);
          break;
        case 'retry': {
          this.connected();
          const r = this.state.recovery.current;
          if (
            !r ||
            r.campaign_id !== c.campaignId ||
            r.job_id !== c.jobId ||
            r.disposition !== 'retryable_failed' ||
            r.profile_username === null
          )
            throw new ClientFault('configuration');
          this.launch('retry', {
            expectedCampaignId: r.campaign_id,
            expectedJobId: c.jobId,
          });
          break;
        }
        case 'save-current': {
          const r = this.state.recovery.current;
          if (!r || !this.state.recovery.canSave) throw new ClientFault('configuration');
          this.clearCooldown(cooldownCancelled);
          const o: RunOptions = { expectedCampaignId: r.campaign_id };
          if (r.job_id) o.expectedJobId = r.job_id;
          this.launch('save-run', o);
          break;
        }
        case 'restore': {
          if (this.state.recovery.current) throw new ClientFault('configuration');
          const r = this.state.recovery.saved.find((r) => r.campaign_id === c.campaignId);
          if (!r) throw new ClientFault('configuration');
          this.clearCooldown(cooldownCancelled);
          this.state.run = {
            phase: 'idle',
            message: 'Restoring recovery; no download is starting',
            startedAt: null,
            updatedAt: null,
            progress: null,
          };
          const o: RunOptions = { expectedCampaignId: r.campaign_id };
          if (r.job_id) o.expectedJobId = r.job_id;
          this.launch('restore-run', o);
          break;
        }
        case 'select-profile': {
          if (
            this.state.recovery.current ||
            !this.state.profiles.some((p) => p.username === c.username)
          )
            throw new ClientFault('configuration');
          if (this.state.selectedProfile !== c.username)
            this.state.run = {
              phase: 'idle',
              message: 'Choose Start when ready',
              startedAt: null,
              updatedAt: null,
              progress: null,
            };
          this.state.selectedProfile = c.username;
          this.state.mode = 'one';
          this.savePreferences();
          this.emit();
          break;
        }
        case 'set-mode':
          if (this.state.recovery.current) throw new ClientFault('configuration');
          this.state.mode = c.mode;
          this.emit();
          break;
        case 'navigate':
          this.navigate(c.address);
          break;
        case 'switch-instagram-account': {
          if (active(this.state)) throw new ClientFault('busy');
          if (this.cooldown)
            return {
              ok: false,
              message: 'Cancel automatic resume before switching Instagram accounts.',
            };
          return await this.ownedManual(async () => {
            this.nativeDialogOpen = !confirmed;
            let response = 1;
            try {
              if (!confirmed) ({ response } = await dialog.showMessageBox(this.window, {
                type: 'question',
                title: '인스타그램 계정 바꾸기',
                message: '지금 계정에서 로그아웃할까요?',
                detail:
                  '이어서 다른 계정으로 로그인할 수 있습니다. 서버 연결과 이어서 받을 작업은 그대로 있습니다.',
                buttons: ['취소', '계정 바꾸기'],
                defaultId: 0,
                cancelId: 0,
                noLink: true,
              }));
            } finally {
              this.nativeDialogOpen = false;
            }
            if (this.closing) throw new ClientFault('cancelled');
            if (response !== 1) return { ok: true, message: 'Account switch cancelled' };
            this.emit();
            await this.browser.switchInstagramAccount();
            return { ok: true, message: 'Sign in to Instagram with the account you want to use' };
          });
        }
        case 'enroll':
          this.launch('enroll', { enrollmentCode: c.code, agentName: c.name });
          break;
      }
      return { ok: true, message: 'Accepted' };
    } catch (error: unknown) {
      return { ok: false, message: this.message(error) };
    }
  }
  private interruptWait(): void {
    if (this.cooldown && isPause(this.cooldown.reason)) return;
    this.clearCooldown(cooldownCancelled);
  }
  private navigate(address: string): void {
    this.interruptWait();
    const task = this.browser.navigate(address);
    this.manual = task;
    void task
      .catch((error) => {
        this.state.browser.message = this.message(error);
        this.eventStage = 'browser';
        this.event('warning', this.message(error));
      })
      .finally(() => {
        if (this.manual === task) this.manual = null;
        this.emit();
      });
  }
  private async ownedManual<T>(work: () => Promise<T>): Promise<T> {
    this.available();
    if (this.closing) throw new ClientFault('cancelled');
    this.interruptWait();
    const task = work();
    this.manual = task;
    try {
      return await task;
    } finally {
      if (this.manual === task) this.manual = null;
      this.emit();
    }
  }
  private lookForServer(): void {
    const { connection } = this.state;
    connection.bootstrapSelected = existsSync(this.bootstrap);
    try {
      connection.server = this.server().origin;
    } catch {
      connection.server = '';
    }
  }
  /** The server that this computer is connected to, from the file the engine wrote then. */
  private server(): URL {
    const [, address] = /^\s*api_url\s*=\s*"([^"\\\x00-\x1f]{1,2048})"\s*$/m.exec(
      existsSync(this.bootstrap) ? readFileSync(this.bootstrap, 'utf8') : '',
    ) ?? [];
    if (!address || !URL.canParse(address)) throw new ClientFault('configuration');
    const url = new URL(address);
    if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password)
      throw new ClientFault('configuration');
    return url;
  }
  /** The next version of the app is ready. A run pauses after the post it is at. */
  makeWay(): void {
    this.ending('app_update');
    this.engine.makeWay();
  }
  /** What the updater shows the server, once this computer is connected. */
  get enrolled(): string | null {
    return this.state.connection.bootstrapSelected ? this.bootstrap : null;
  }
  async stop(): Promise<void> {
    this.clearCooldown(cooldownCancelled);
    await this.stopEngine('operator_requested');
    if (this.task) await this.task;
    if (this.manual) await this.manual;
  }
  async close(): Promise<void> {
    this.closing = true;
    powerMonitor.removeListener('resume', this.woke);
    this.captions.close();
    this.keptWait = this.waitToKeep();
    this.clearCooldown();
    if (this.slowDownTimer) clearTimeout(this.slowDownTimer);
    await this.stopEngine('app_closing');
    if (this.task) await this.task;
    if (this.manual && !this.nativeDialogOpen) await this.manual;
    if (this.persistTimer) {
      clearTimeout(this.persistTimer);
      this.persistTimer = null;
    }
    this.persist();
    if (this.traces) await this.traceOperation(() => this.traces!.close());
    if (this.emitTimer) {
      clearTimeout(this.emitTimer);
      this.emitTimer = null;
    }
  }
}
