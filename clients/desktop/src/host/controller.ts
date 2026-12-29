/**
 * The app's host: it owns the state, the engine and the browser, and does what the owner asks
 * one after the other. What waits, is kept, recorded or shown is in `controller/`.
 */
import type { News, Situation } from '../../../../ui/src/words';
import { dialog, powerMonitor, shell } from 'electron';
import type { BrowserWindow } from 'electron';
import { join } from 'node:path';
import { randomUUID } from 'node:crypto';
import {
  emptyState,
  type Activity,
  type CommandReply,
  type DesktopState,
  type Preferences,
  type Progress,
} from './contracts';
import { BrowserHost, type BrowserCommandFailure } from './browser';
import { EngineHost } from './engine';
import type { Mode, RunOptions } from './engine/types';
import { ClientFault, type Catalog } from './protocol';
import { refused } from './refusal';
import type { Storage } from './storage';
import type { CaptionDesk, HostSystem } from './system';
import { unchosen, type Chosen } from './chosen';
import type { TraceInput } from './trace';
import type { Chooses, Live, Traced } from './types';
import {
  claimWaitMessages,
  claimWaitRecoveryGuidance,
  isActive,
  isClaimWait,
} from './run-presentation';
import { failureSnapshot, failureWords } from './controller/browser-failure';
import { command } from './controller/command';
import { Diagnostics } from './controller/diagnostics';
import { Endings, looks, nothing } from './controller/ending';
import { KeptRun } from './controller/kept-run';
import { idleRun, RecoveryView } from './controller/recovery';
import { giveUpConnecting, lookForServer, serverAddress, waitsToConnect } from './controller/server-address';
import {
  automaticResumeCancelled,
  Waiting,
  type Cooldown,
} from './controller/waiting';
import { stands, wordsOf } from './controller/words';

/** A run of all goes on without these profiles. */
const PASSED: Partial<Record<News, Situation>> = {
  private_passed: 'profile_private',
  gone_passed: 'profile_gone',
  whose_passed: 'profile_replaced',
  list_passed: 'list_unread',
};

const slowDownReportMs = 2_000;
type LaunchContext = { automatic: Cooldown } | { cooldown: Cooldown };
export class Controller {
  readonly state = emptyState();
  readonly engine: EngineHost;
  readonly captions: CaptionDesk;
  private readonly diagnostics: Diagnostics;
  private readonly waiting: Waiting;
  private readonly endings: Endings;
  private readonly kept: KeptRun;
  private readonly recovery = new RecoveryView(this.state);
  private readonly bootstrap: string;
  private task: Promise<void> | null = null;
  private manual: Promise<unknown> | null = null;
  private nativeDialogOpen = false;
  private nextEvent = 0;
  private emitTimer: ReturnType<typeof setTimeout> | null = null;
  private eventStage: Activity['stage'] = 'system';
  private invocation = '';
  /** The run that was asked to pause for the next version. */
  private makesWay = '';
  private closing = false;
  private slowDownTimer: ReturnType<typeof setTimeout> | null = null;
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
    { trace, chosen = () => unchosen, ...live }: Partial<Live & Traced & Chooses> = {},
  ) {
    const loaded = storage.load();
    this.bootstrap = loaded.bootstrap;
    this.state.preferences = loaded.settings;
    this.state.selectedProfile = loaded.selectedProfile;
    if (loaded.everybody) this.state.mode = 'all';
    lookForServer(this.state.connection, this.bootstrap);
    const changed = (): void => {
      if (!this.closing) this.emit();
    };
    this.diagnostics = new Diagnostics(
      this.state,
      system.files,
      { operations: storage.operations, resources: paths.resources },
      changed,
      trace,
    );
    void this.diagnostics.configure(loaded.settings.extensiveTracing);
    this.waiting = this.waits(chosen);
    this.endings = new Endings({
      state: this.state,
      browser,
      waiting: this.waiting,
      bootstrap: this.bootstrap,
      event: (level, message, context) => this.event(level, message, context),
      message: (error) => this.message(error),
    });
    this.kept = new KeptRun(
      this.state,
      browser,
      system.files,
      storage.operations,
      this.waiting,
      () => this.emit(),
    );
    this.engine = new EngineHost({
      enginePath: paths.engine,
      processorPath: paths.processor,
      resources: paths.resources,
      cwd: paths.resources,
      programs: system.programs,
      browser: async (request, signal) => {
        const attempt = this.waiting.browserAsked();
        const reply = await browser.handle(request, signal, (facts) => this.browserFailure(facts));
        if (attempt && request.op === 'begin') this.waiting.browserBegan(attempt);
        return reply;
      },
      ...live,
      paceFacts: () => browser.paceFacts(),
      event: (level, message, news) => this.event(level, message, news),
      claimWait: (reason) => {
        if (!isActive(this.state.run) || this.state.run.phase === 'stopping') return;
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
      connecting: (digits) => {
        this.state.connection.digits = digits;
        this.emit();
      },
      processing: (snapshot) => {
        this.state.processing = snapshot;
        this.emit();
      },
      catalog: (c) => this.adoptCatalog(c),
      trace: (frame) => this.diagnostics.native(frame),
    });
    this.kept.restore();
    this.captions = system.captionDesk({
      storage,
      engine: paths.engine,
      state: this.state,
      changed,
      chosen,
    });
    powerMonitor.on('resume', this.woke);
  }
  /** What the wait may know and do here. */
  private waits(chosen: () => Chosen): Waiting {
    const { state, browser, window } = this;
    return new Waiting({
      state,
      browser,
      window,
      busy: () => this.busy,
      closing: () => this.closing,
      restHours: () => chosen().limit_rest_hours,
      look: (cooldown) => this.launch('profiles', {}, { cooldown }),
      resume: (cooldown) => this.start(true, cooldown),
      stopForBrowser: () => void this.stopEngine('browser_used'),
      tookAway: () =>
        this.event('info', 'The waiting run ended on the server; another computer may have it.', {
          news: 'wait_taken',
        }),
      persist: () => this.kept.save(),
      emit: () => this.emit(),
    });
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
    this.diagnostics.record(input);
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
    this.state.connection.asksOn = waitsToConnect(this.bootstrap);
    if (this.state.connection.asksOn) this.launch('enroll');
    else if (this.state.connection.bootstrapSelected) {
      const cooldown = this.waiting.restore();
      this.launch('profiles', {}, cooldown ? { cooldown } : undefined);
    } else {
      this.state.connection.phase = 'unknown';
      this.state.connection.message = 'Connect this computer in Settings';
      this.emit();
    }
  }
  /** A page answered with 429 outside of a run. The server should know before the next one. */
  slowedDown(said?: string): void {
    if (this.closing) return;
    const last = this.browser.lastSlowDown;
    const at = said === undefined && last ? last.at_ms : Date.now();
    const retry = said === undefined ? last?.retry_after_at_ms : undefined;
    this.state.refused = refused(this.state.refused, { at, source: 'page', ...(said ? { said } : {}), ...(retry ? { retryAfterAt: retry } : {}) });
    this.emit();
    // The words tell nothing new to the server.
    if (said !== undefined) return this.kept.saveSoon();
    // The engine finds it there later, also when the app is closed now.
    this.kept.saveSoon();
    if (this.slowDownTimer) return;
    this.slowDownTimer = setTimeout(() => {
      this.slowDownTimer = null;
      // A run tells it with its own next question.
      if (this.closing || isActive(this.state.run)) return;
      if (this.busy) {
        this.slowedDown();
        return;
      }
      if (this.state.connection.phase !== 'ready') return;
      // During a wait it makes the wait longer and uses up no resume.
      const cooldown = this.waiting.hold();
      this.launch('profiles', {}, cooldown ? { cooldown } : undefined);
    }, slowDownReportMs);
  }
  browserChanged(patch: Partial<DesktopState['browser']>): void {
    Object.assign(this.state.browser, patch);
    this.emit();
  }
  browserNote(message: string): void {
    this.event('info', message, { stage: 'browser', preserveRunMessage: true });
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
      this.system.files.write(
        join(this.storage.operations, 'last-browser-failure.json'),
        failureSnapshot(facts),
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
    this.event('warning', failureWords(facts), { stage: 'browser', preserveRunMessage: true });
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
    const { run } = this.state;
    const missed = told.news && PASSED[told.news];
    const profile = missed && run.progress?.profile;
    if (missed && profile) (run.passed ??= []).push({ name: profile, situation: missed });
    this.state.activity.push({
      id: ++this.nextEvent,
      at: now,
      level,
      stage,
      message,
      ...told,
      ...(profile ? { profile } : {}),
    });
    this.state.activity = this.state.activity.slice(-500);
    if (isActive(this.state.run) && !isClaimWait(this.state.run) && !preserveRunMessage) {
      this.state.run.message = message;
      stands(this.state.run, told.news === 'review_asked' ? 'check_screen' : undefined);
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
    this.kept.saveSoon();
  }
  private adoptCatalog(c: Catalog): void {
    const previous = this.state.recovery.current;
    this.state.profiles = [...c.profiles].sort((a, b) => a.username.localeCompare(b.username));
    this.state.recovery = { current: c.recovery, saved: c.saved_runs, canSave: c.can_save_current };
    this.waiting.saw(c);
    const { mode, selectedProfile } = this.state;
    this.recovery.show(c, previous);
    // The work that the server keeps decides who is chosen, also for the next start of the app.
    if (mode !== this.state.mode || selectedProfile !== this.state.selectedProfile)
      this.savePreferences();
    this.emit();
    this.kept.saveSoon();
  }
  private savePreferences(): void {
    try {
      this.storage.save({
        settings: this.state.preferences,
        selectedProfile: this.state.selectedProfile,
        everybody: this.state.mode === 'all',
        bootstrap: this.bootstrap,
      });
      this.state.storageWarning = false;
    } catch {
      this.state.storageWarning = true;
    }
    this.emit();
  }
  private launch(mode: Mode, input: RunOptions = {}, context?: LaunchContext): void {
    if (this.busy) throw new ClientFault('busy');
    const running = mode === 'run' || mode === 'retry';
    const invocation = randomUUID();
    const epoch = this.waiting.epoch;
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
        // The same work goes on after a rest or a pause.
        ...(input.campaignId && preservedRun.passed ? { passed: preservedRun.passed } : {}),
      };
    }
    delete this.state.connection.digits;
    if (mode === 'enroll') delete this.state.connection.refusal;
    if (looks.includes(mode)) {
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
      const after = nothing();
      try {
        if (running) this.captions.refresh();
        const outcome = await this.engine.run(mode, this.bootstrap, input);
        if (this.invocation !== invocation) return;
        if (running)
          await this.endings.run(input, outcome, { automatic, epoch, preservedRun }, after);
        else Object.assign(after, this.endings.look(mode, outcome));
      } catch (error: unknown) {
        after.unanswered = true;
        await this.endings.failed(mode, running, error);
      } finally {
        if (automatic) this.waiting.release(automatic);
        if (this.invocation === invocation) {
          this.task = null;
          delete this.state.connection.digits;
          delete this.state.connection.givingUp;
          this.emit();
          this.kept.save();
          if (!this.closing) {
            if (context && 'cooldown' in context)
              this.waiting.verify(context.cooldown, after);
            else if (after.pending && this.waiting.current === after.pending)
              this.launch('profiles', {}, { cooldown: after.pending });
            else if (after.refresh) this.launch('profiles');
          }
        }
      }
    })();
  }
  private message(error: unknown): string {
    return wordsOf(error, () => {
      const { run } = this.state;
      if (this.manual !== null && !this.nativeDialogOpen)
        return 'Wait for the current browser operation to settle';
      if (run.phase === 'stopping')
        return 'Wait for the current run to stop; recovery is preserved';
      if (isClaimWait(run))
        return run.claimWait === 'browser_busy'
          ? `${claimWaitRecoveryGuidance} Open Manage queue to review server jobs.`
          : 'MuseLens is waiting for this job. Choose Stop run to leave its checkpoint paused.';
      if (isActive(run)) return 'A campaign is running. Stop and preserve it before another action.';
      return undefined;
    });
  }
  private available(): void {
    if (this.busy) throw new ClientFault('busy');
    if (this.browser.quarantined) throw new ClientFault('browser_quarantined');
  }
  private connected(): void {
    if (this.state.connection.phase !== 'ready') throw new ClientFault('configuration');
  }
  private start(resume: boolean, automatic?: Cooldown, sameProfile?: string): void {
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
        options.expectedJobId = this.waiting.take(automatic);
        try {
          this.launch('run', options, { automatic });
        } catch (error: unknown) {
          this.waiting.release(automatic);
          throw error;
        }
      } else this.launch('run', sameProfile ? { ...options, sameProfile } : options);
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
      if (c.type === 'stop') return this.stopRun();
      if (c.type === 'stop-enroll') return this.stopEnrolling();
      switch (c.type) {
        case 'auto-captions':
        case 'caption-status':
        case 'caption-choice':
          return await this.captions.execute(c);
      }
      if (c.type === 'preferences') return await this.prefer(c.changes);
      if (c.type === 'open-photo-library') {
        await shell.openExternal(new URL('/app/gallery', serverAddress(this.bootstrap)).href);
        return { ok: true, message: 'Photo library opened. Sign in to Administration if prompted.' };
      }
      if (c.type === 'resume' && this.waiting.current)
        return {
          ok: false,
          message:
            this.waiting.current.reason === null
              ? 'Instagram cooldown is active. Wait or cancel automatic resume.'
              : 'The shared pace asks to wait. Wait or cancel automatic resume.',
        };
      this.available();
      switch (c.type) {
        case 'refresh-profiles':
          this.launch('profiles');
          break;
        case 'check-connection':
          this.check();
          break;
        case 'start':
          this.start(false);
          break;
        case 'resume':
          this.start(true, undefined, c.sameProfile);
          break;
        case 'retry':
          this.retry(c.campaignId, c.jobId);
          break;
        case 'save-current':
          this.saveCurrent();
          break;
        case 'restore':
          this.restore(c.campaignId);
          break;
        case 'select-profile':
          this.selectProfile(c.username);
          break;
        case 'set-mode':
          if (this.state.recovery.current) throw new ClientFault('configuration');
          if (this.state.mode !== c.mode || this.state.run.phase === 'needs_attention') this.state.run = idleRun('Choose Start when ready');
          this.state.mode = c.mode;
          this.savePreferences();
          break;
        case 'navigate':
          this.navigate(c.address);
          break;
        case 'switch-instagram-account':
          return await this.switchAccount(confirmed);
        case 'enroll':
          this.state.connection.asksOn = false;
          this.launch('enroll', { enrollmentCode: c.code, agentName: c.name });
          break;
      }
      return { ok: true, message: 'Accepted' };
    } catch (error: unknown) {
      return { ok: false, message: this.message(error), code: error instanceof ClientFault ? error.code : 'failed' };
    }
  }
  private stopRun(): CommandReply {
    const waiting = this.waiting.current !== null;
    this.waiting.cancel();
    // Looking at the profiles is nothing to stop, and it would seem to have failed.
    const running = isActive(this.state.run) && this.engine.busy;
    if (running) {
      this.state.run.phase = 'stopping';
      this.emit();
      void this.stopEngine('operator_requested');
    }
    return {
      ok: true,
      message: waiting
        ? automaticResumeCancelled
        : running
          ? 'Settling owned work; recovery is preserved'
          : 'No campaign is running',
    };
  }
  /** A server that was away when the app opened may still wait for its owner to accept this computer. */
  private check(): void {
    const { connection } = this.state;
    delete connection.refusal;
    connection.asksOn &&= waitsToConnect(this.bootstrap);
    this.launch(connection.asksOn ? 'enroll' : 'check');
  }
  private stopEnrolling(): CommandReply {
    if (this.state.connection.phase !== 'enrolling' || !this.engine.busy)
      return { ok: false, message: 'This computer is not being connected' };
    giveUpConnecting(this.bootstrap);
    this.state.connection.asksOn = false;
    this.state.connection.givingUp = true;
    this.emit();
    void this.stopEngine('operator_requested');
    return { ok: true, message: 'Accepted' };
  }
  private async prefer(changes: Partial<Preferences>): Promise<CommandReply> {
    this.state.preferences = { ...this.state.preferences, ...changes };
    this.savePreferences();
    const tracingReady =
      changes.extensiveTracing === undefined ||
      (await this.diagnostics.configure(changes.extensiveTracing));
    return {
      ok: !this.state.storageWarning && tracingReady,
      message: this.state.storageWarning
        ? 'Settings could not be saved'
        : tracingReady
          ? 'Settings saved'
          : 'Settings saved; diagnostic capture is unavailable',
    };
  }
  private retry(campaignId: string, jobId: string): void {
    this.connected();
    const r = this.state.recovery.current;
    if (
      !r ||
      r.campaign_id !== campaignId ||
      r.job_id !== jobId ||
      r.disposition !== 'retryable_failed' ||
      r.profile_username === null
    )
      throw new ClientFault('configuration');
    this.launch('retry', { expectedCampaignId: r.campaign_id, expectedJobId: jobId });
  }
  private saveCurrent(): void {
    const r = this.state.recovery.current;
    if (!r || !this.state.recovery.canSave) throw new ClientFault('configuration');
    this.waiting.cancel();
    this.launch('save-run', expected(r));
  }
  private restore(campaignId: string): void {
    if (this.state.recovery.current) throw new ClientFault('configuration');
    const r = this.state.recovery.saved.find((saved) => saved.campaign_id === campaignId);
    if (!r) throw new ClientFault('configuration');
    this.waiting.cancel();
    this.state.run = idleRun('Restoring recovery; no download is starting');
    this.launch('restore-run', expected(r));
    // The owner chose whose work it is. That stays so, also if the server ended the work meanwhile.
    this.state.mode = r.profile_username === null ? 'all' : 'one';
    if (r.profile_username) this.state.selectedProfile = r.profile_username;
    this.savePreferences();
  }
  private selectProfile(name: string): void {
    const { state } = this;
    if (state.recovery.current || !state.profiles.some((p) => p.username === name))
      throw new ClientFault('configuration');
    if (state.selectedProfile !== name || state.run.phase === 'needs_attention') state.run = idleRun('Choose Start when ready');
    state.selectedProfile = name;
    state.mode = 'one';
    this.savePreferences();
    this.emit();
  }
  private async switchAccount(confirmed: boolean): Promise<CommandReply> {
    if (isActive(this.state.run)) throw new ClientFault('busy');
    if (this.waiting.current)
      return {
        ok: false,
        message: 'Cancel automatic resume before switching Instagram accounts.',
      };
    return this.ownedManual(async () => {
      const agreed = confirmed || (await this.asksToSwitch());
      if (this.closing) throw new ClientFault('cancelled');
      if (!agreed) return { ok: true, message: 'Account switch cancelled' };
      this.emit();
      await this.browser.switchInstagramAccount();
      return { ok: true, message: 'Sign in to Instagram with the account you want to use' };
    });
  }
  private async asksToSwitch(): Promise<boolean> {
    this.nativeDialogOpen = true;
    try {
      const { response } = await dialog.showMessageBox(this.window, {
        type: 'question',
        title: '인스타그램 계정 바꾸기',
        message: '지금 계정에서 로그아웃할까요?',
        detail:
          '이어서 다른 계정으로 로그인할 수 있습니다. 서버 연결과 이어서 받을 작업은 그대로 있습니다.',
        buttons: ['취소', '계정 바꾸기'],
        defaultId: 0,
        cancelId: 0,
        noLink: true,
      });
      return response === 1;
    } finally {
      this.nativeDialogOpen = false;
    }
  }
  private navigate(address: string): void {
    this.waiting.interrupt();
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
    this.waiting.interrupt();
    const task = work();
    this.manual = task;
    try {
      return await task;
    } finally {
      if (this.manual === task) this.manual = null;
      this.emit();
    }
  }
  /** The next version of the app is ready. A run pauses after the post it is at. It is asked once,
   * as the updater looks again with all news, and asking is news. */
  makeWay(): void {
    if (this.makesWay === this.invocation || !this.engine.makeWay()) return;
    this.makesWay = this.invocation;
    this.ending('app_update');
  }
  /** What the updater shows the server, once this computer is connected. */
  get enrolled(): string | null {
    return this.state.connection.bootstrapSelected ? this.bootstrap : null;
  }
  async stop(): Promise<void> {
    this.waiting.cancel();
    await this.stopEngine('operator_requested');
    if (this.task) await this.task;
    if (this.manual) await this.manual;
  }
  async close(): Promise<void> {
    this.closing = true;
    powerMonitor.removeListener('resume', this.woke);
    this.captions.close();
    this.waiting.close();
    if (this.slowDownTimer) clearTimeout(this.slowDownTimer);
    await this.stopEngine('app_closing');
    if (this.manual && !this.nativeDialogOpen) this.browser.leave();
    // However this work ended, what the run knows is kept.
    await Promise.allSettled([this.task, this.nativeDialogOpen ? null : this.manual]);
    this.kept.close();
    await this.diagnostics.close();
    if (this.emitTimer) {
      clearTimeout(this.emitTimer);
      this.emitTimer = null;
    }
  }
}

/** The kept run that a mode is about, and no other. */
function expected(run: { campaign_id: string; job_id: string | null }): RunOptions {
  const options: RunOptions = { expectedCampaignId: run.campaign_id };
  if (run.job_id) options.expectedJobId = run.job_id;
  return options;
}
