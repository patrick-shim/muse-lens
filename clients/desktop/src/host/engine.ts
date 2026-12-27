import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { isAbsolute, normalize } from 'node:path';
import { isNews, isSituation, type News, type Situation } from '../../../../ui/src/words';
import {
  claimWaitReasons,
  type ClaimWaitReason,
  type ProcessingStatus,
  type Progress,
} from './contracts';
import { AwakeLimit } from './awake-limit';
import type { Programs } from './system';
import {
  catalog,
  ClientFault,
  exact,
  integer,
  Lines,
  TraceLines,
  object,
  parseStrict,
  progress,
  processing,
  request,
  safeText,
  username,
  uuid,
} from './protocol';
import type { Catalog, Request, Result } from './protocol';

const photoSteps = ['downloading', 'comparing', 'person', 'sending', 'sent', 'kept', 'no_person'] as const;
const pauseReasons = ['step', 'limit', 'rest', 'slow_down'] as const;
/** What happens to one photo right now. */
export interface PhotoNews {
  post: string;
  slide: number;
  step: (typeof photoSteps)[number];
  /** A small JPEG in base64. */
  picture: string | null;
  /** How sure the detector is that somebody is in it. */
  person: number | null;
  /** Where that somebody is, as shares of the photo: left, top, width, height. */
  outline: [number, number, number, number] | null;
  /** When the post was published. */
  posted: string | null;
  /** The name of the photo in the archive, once it was sent. */
  sha256: string | null;
}
/** The engine waits this long before it goes on by itself. */
export interface PauseNews {
  reason: (typeof pauseReasons)[number];
  seconds: number;
}
function photoNews(frame: Record<string, unknown>): PhotoNews {
  exact(frame, ['v', 'type', 'post', 'slide', 'step', 'picture', 'person', 'outline', 'posted', 'sha256']);
  const { post, slide, picture, person, outline, posted, sha256 } = frame;
  const step = photoSteps.find((value) => value === frame['step']);
  if (
    typeof post !== 'string' ||
    !/^[A-Za-z0-9_-]{1,64}$/.test(post) ||
    !integer(slide) ||
    step === undefined ||
    (picture !== null &&
      (typeof picture !== 'string' || picture.length > 600_000 || !/^[A-Za-z0-9+/]+={0,2}$/.test(picture))) ||
    (person !== null && (typeof person !== 'number' || !(person >= 0 && person <= 1))) ||
    (outline !== null &&
      (!Array.isArray(outline) ||
        outline.length !== 4 ||
        !outline.every((part) => typeof part === 'number' && part >= 0 && part <= 1))) ||
    (posted !== null && (typeof posted !== 'string' || posted.length > 40 || Number.isNaN(Date.parse(posted)))) ||
    (sha256 !== null && (typeof sha256 !== 'string' || !/^[0-9a-f]{64}$/.test(sha256)))
  )
    throw new ClientFault('protocol');
  return {
    post,
    slide,
    step,
    picture,
    person,
    outline: outline as PhotoNews['outline'],
    posted,
    sha256,
  };
}
function pauseNews(frame: Record<string, unknown>): PauseNews {
  exact(frame, ['v', 'type', 'reason', 'seconds']);
  const reason = pauseReasons.find((value) => value === frame['reason']);
  if (reason === undefined || !integer(frame['seconds'], 86_400)) throw new ClientFault('protocol');
  return { reason, seconds: frame['seconds'] };
}

export interface EngineOptions {
  enginePath: string;
  processorPath: string;
  resources: string;
  cwd: string;
  /** How this system starts and ends them. */
  programs: Programs;
  browser: (request: Request, signal: AbortSignal) => Promise<string>;
  /** `news` is what the owner is told of it, with its number. */
  event: (
    level: 'info' | 'warning' | 'error',
    message: string,
    news?: { news: News; count?: number },
  ) => void;
  progress: (p: Progress) => void;
  claimWait?: (reason: ClaimWaitReason | null) => void;
  processing?: (p: ProcessingStatus) => void;
  /** For the screen only. */
  photo?: (news: PhotoNews) => void;
  pause?: (news: PauseNews) => void;
  catalog: (c: Catalog) => void;
  trace?: (frame: unknown) => void;
  /** Totals of the browser for the shared pace. */
  paceFacts?: () => Promise<string>;
}
export type Mode =
  'check' | 'profiles' | 'run' | 'retry' | 'enroll' | 'save-run' | 'restore-run';
export interface RunOptions {
  profile?: string;
  campaignId?: string;
  expectedCampaignId?: string;
  expectedJobId?: string;
  enrollmentCode?: string;
  agentName?: string;
}
export interface Outcome {
  result: Result;
  catalog: Catalog | null;
  exitCode: number;
  transportValid: boolean;
  stopped: boolean;
}

type Timer = ReturnType<typeof setTimeout>;
type ProcessorOptions = Pick<EngineOptions, 'processorPath' | 'resources' | 'cwd' | 'programs'>;
type PendingProcessing = {
  id: number;
  resolve: (value: string) => void;
  reject: (error: ClientFault) => void;
  clean: () => void;
};
const MAX_FRAME = 1_048_576;
const MAX_PROFILES_FRAME = 4_194_304;
const modes: Mode[] = [
  'check',
  'profiles',
  'run',
  'retry',
  'enroll',
  'save-run',
  'restore-run',
];
const campaigns = (mode: Mode): boolean => mode === 'run' || mode === 'retry';

function path(value: string): string {
  if (!isAbsolute(value) || normalize(value) !== value || /[\x00-\x1f\x7f]/.test(value))
    throw new ClientFault('configuration');
  return value;
}
function start(programs: Programs, executable: string, args: string[], cwd: string): ChildProcessWithoutNullStreams {
  return spawn(executable, args, {
    cwd,
    env: programs.environment(),
    windowsHide: true,
    stdio: ['pipe', 'pipe', 'pipe'],
  });
}
function redact(value: string, localPaths: RegExp): string {
  return value
    .replace(/https?:\/\/\S+/gi, '[remote route]')
    .replace(/\b[0-9a-f]{64,128}\b/gi, '[digest omitted]')
    .replace(
      /iga1\.\S+|bearer\s+\S+|(?:cookie|token|password)\s*[=:]\s*\S+/gi,
      '[private value omitted]',
    )
    .replace(localPaths, '[local path omitted]');
}
function failure(message: string, situation: Situation = 'engine_ended'): Result {
  return { v: 1, type: 'result', ok: false, message, situation, summary: {} };
}
function result(frame: Record<string, unknown>, localPaths: RegExp): Result {
  const { situation, ...rest } = frame;
  exact(rest, ['v', 'type', 'ok', 'message', 'summary']);
  if (situation !== undefined && (frame['ok'] !== false || !isSituation(situation)))
    throw new ClientFault('protocol');
  if (frame['v'] !== 1 || frame['type'] !== 'result' || typeof frame['ok'] !== 'boolean')
    throw new ClientFault('protocol');
  const summary = object(frame['summary']);
  if (
    Object.keys(summary).length > 64 ||
    Object.entries(summary).some(
      ([key, value]) => !/^[a-z][a-z_]{0,47}$/.test(key) || !integer(value),
    )
  )
    throw new ClientFault('protocol');
  return {
    v: 1,
    type: 'result',
    ok: frame['ok'],
    message: redact(safeText(frame['message'], 4096), localPaths),
    ...(situation === undefined ? {} : { situation }),
    summary: summary as Record<string, number>,
  };
}
function write(child: ChildProcessWithoutNullStreams, frame: unknown, failed: () => void): void {
  const data = Buffer.from(`${JSON.stringify(frame)}\n`);
  if (data.length > MAX_FRAME || child.stdin.destroyed || child.stdin.writableEnded) {
    failed();
    return;
  }
  child.stdin.write(data, (error) => {
    if (error) failed();
  });
}
function signal(child: ChildProcessWithoutNullStreams | null, name: NodeJS.Signals): void {
  if (child !== null && child.exitCode === null && child.signalCode === null) {
    try {
      child.kill(name);
    } catch {
      /* The close event still owns settlement. */
    }
  }
}
function observe(action: () => void): void {
  try {
    action();
  } catch {
    /* A presentation observer cannot change campaign authority. */
  }
}

/** One serial native helper belongs to exactly one engine invocation. */
export class NativeProcessorHost {
  private child: ChildProcessWithoutNullStreams | null = null;
  private pending: PendingProcessing | null = null;
  private lastId = 0;
  private unavailable = false;
  private closing = false;
  private discard = false;
  private ended = false;
  private closed: Promise<void> = Promise.resolve();
  private closingWork: Promise<void> | null = null;
  private timers = new Set<Timer>();

  constructor(
    private readonly options: ProcessorOptions,
    private readonly onFault: () => void = () => {},
  ) {
    path(options.processorPath);
    path(options.resources);
    path(options.cwd);
  }

  request(value: Request, abort: AbortSignal): Promise<string> {
    const checked = request(object(value), 'native');
    if (
      checked.generation !== 0 ||
      !['processing_readiness', 'analyze_image', 'inspect_image'].includes(checked.op)
    )
      return Promise.reject(new ClientFault('protocol'));
    if (this.unavailable || this.closing)
      return Promise.reject(new ClientFault('processing_failed'));
    if (this.pending !== null) return Promise.reject(new ClientFault('busy'));
    if (checked.id <= this.lastId) return Promise.reject(new ClientFault('protocol'));
    if (abort.aborted) return Promise.reject(new ClientFault('cancelled'));
    this.lastId = checked.id;
    try {
      this.start();
    } catch {
      this.fail(new ClientFault('processing_failed'), true);
      return Promise.reject(new ClientFault('processing_failed'));
    }
    return new Promise<string>((resolve, reject) => {
      const cancelled = (): void => {
        this.fail(new ClientFault('cancelled'), false);
      };
      const limit = new AwakeLimit(checked.timeout * 1000, () => {
        this.fail(new ClientFault('timeout'), false);
      });
      const clean = (): void => {
        limit.clear();
        abort.removeEventListener('abort', cancelled);
      };
      this.pending = { id: checked.id, resolve, reject, clean };
      abort.addEventListener('abort', cancelled, { once: true });
      if (abort.aborted) {
        cancelled();
        return;
      }
      const child = this.child;
      if (child === null) {
        this.fail(new ClientFault('processing_failed'), true);
        return;
      }
      write(child, checked, () => {
        this.fail(new ClientFault('processing_failed'), true);
      });
    });
  }

  private start(): void {
    if (this.child !== null) return;
    const child = start(
      this.options.programs,
      this.options.processorPath,
      ['--resources', this.options.resources],
      this.options.cwd,
    );
    this.child = child;
    const lines = new Lines();
    this.closed = new Promise<void>((resolve) => {
      child.once('close', (code, killedBy) => {
        for (const timer of this.timers) clearTimeout(timer);
        this.timers.clear();
        if (!this.discard && (!this.closing || !this.ended || code !== 0 || killedBy !== null))
          this.fail(new ClientFault('processing_failed'), true);
        if (this.pending !== null) this.fail(new ClientFault('processing_failed'), !this.closing);
        this.unavailable = true;
        resolve();
      });
    });
    child.stderr.resume();
    child.stderr.on('error', () => {
      this.fail(new ClientFault('processing_failed'), true);
    });
    child.stdin.on('error', () => {
      if (!this.discard) this.fail(new ClientFault('processing_failed'), true);
    });
    child.on('error', () => {
      this.fail(new ClientFault('processing_failed'), true);
    });
    child.once('exit', () => {
      if (!this.closing && !this.discard) this.fail(new ClientFault('processing_failed'), true);
      this.timers.add(
        setTimeout(() => {
          if (!this.discard && !this.ended) this.fail(new ClientFault('protocol'), true);
          child.stdout.destroy();
          child.stderr.destroy();
          child.stdin.destroy();
        }, 1000),
      );
    });
    child.stdout.on('data', (chunk: Buffer) => {
      if (this.discard) return;
      try {
        for (const line of lines.accept(chunk)) {
          const frame = object(parseStrict(line)),
            pending = this.pending;
          if (
            pending === null ||
            frame['v'] !== 1 ||
            frame['type'] !== 'response' ||
            frame['id'] !== pending.id ||
            frame['generation'] !== 0 ||
            typeof frame['ok'] !== 'boolean'
          )
            throw new ClientFault('protocol');
          exact(
            frame,
            frame['ok']
              ? ['v', 'type', 'id', 'generation', 'ok', 'result']
              : ['v', 'type', 'id', 'generation', 'ok', 'code'],
          );
          if (frame['ok']) {
            if (typeof frame['result'] !== 'string') throw new ClientFault('protocol');
            this.pending = null;
            pending.clean();
            pending.resolve(frame['result']);
          } else {
            if (
              typeof frame['code'] !== 'string' ||
              !['busy', 'cancelled', 'timeout', 'processing_failed'].includes(frame['code'])
            )
              throw new ClientFault('protocol');
            this.pending = null;
            pending.clean();
            pending.reject(
              new ClientFault(
                frame['code'] as 'busy' | 'cancelled' | 'timeout' | 'processing_failed',
              ),
            );
          }
        }
      } catch {
        this.fail(new ClientFault('protocol'), true);
      }
    });
    child.stdout.on('end', () => {
      if (!this.discard) {
        try {
          lines.finish();
          this.ended = true;
        } catch {
          this.fail(new ClientFault('protocol'), true);
        }
      }
    });
    child.stdout.on('error', () => {
      if (!this.discard) this.fail(new ClientFault('processing_failed'), true);
    });
  }

  private fail(error: ClientFault, invalid: boolean): void {
    const first = !this.unavailable;
    this.unavailable = true;
    this.discard = true;
    const pending = this.pending;
    this.pending = null;
    if (pending !== null) {
      pending.clean();
      pending.reject(error);
    }
    if (invalid && first) observe(this.onFault);
    signal(this.child, 'SIGTERM');
    if (first) {
      const timer = setTimeout(() => {
        signal(this.child, 'SIGKILL');
      }, 1000);
      this.timers.add(timer);
    }
  }

  close(): Promise<void> {
    if (this.closingWork !== null) return this.closingWork;
    this.closing = true;
    if (this.pending !== null) this.fail(new ClientFault('cancelled'), false);
    const child = this.child;
    if (child === null) {
      this.unavailable = true;
      return Promise.resolve();
    }
    if (!this.unavailable) child.stdin.end();
    const terminate = setTimeout(() => {
      this.fail(new ClientFault('processing_failed'), true);
    }, 1000);
    this.timers.add(terminate);
    this.closingWork = this.closed;
    return this.closingWork;
  }
}

interface Invocation {
  mode: Mode;
  child: ChildProcessWithoutNullStreams;
  processor: NativeProcessorHost;
  abort: AbortController;
  generation: number;
  session: boolean;
  lastId: number;
  pendingBrowser: AbortController | null;
  browserSettlement: Promise<void> | null;
  result: Result | null;
  catalog: Catalog | null;
  invalid: boolean;
  /** The engine was asked to end. */
  ending: boolean;
  stopped: boolean;
  ended: boolean;
  finished: boolean;
  timers: Set<Timer>;
  completion: Promise<Outcome>;
  resolve: (value: Outcome) => void;
}

/** Only validated inherited-pipe frames can issue browser or processing work. */
export class EngineHost {
  private current: Invocation | null = null;
  constructor(private readonly options: EngineOptions) {
    path(options.enginePath);
    path(options.processorPath);
    path(options.resources);
    path(options.cwd);
  }
  get busy(): boolean {
    return this.current !== null;
  }

  run(mode: Mode, bootstrap: string, input: RunOptions = {}): Promise<Outcome> {
    if (this.busy) return Promise.reject(new ClientFault('busy'));
    const args = this.arguments(mode, bootstrap, input);
    let resolve: (value: Outcome) => void = () => {};
    const completion = new Promise<Outcome>((done) => {
      resolve = done;
    });
    let child: ChildProcessWithoutNullStreams;
    try {
      child = start(this.options.programs, this.options.enginePath, args, this.options.cwd);
    } catch {
      return Promise.resolve({
        result: failure('The client engine could not start. Recovery state was preserved.'),
        catalog: null,
        exitCode: 1,
        transportValid: false,
        stopped: false,
      });
    }
    const invocation: Invocation = {
      mode,
      child,
      processor: new NativeProcessorHost(this.options, () => {
        this.fault(invocation);
      }),
      abort: new AbortController(),
      generation: 0,
      session: false,
      lastId: 0,
      pendingBrowser: null,
      browserSettlement: null,
      result: null,
      catalog: null,
      invalid: false,
      ending: false,
      stopped: false,
      ended: false,
      finished: false,
      timers: new Set(),
      completion,
      resolve,
    };
    this.current = invocation;
    const frameLimit = mode === 'profiles' ? MAX_PROFILES_FRAME : MAX_FRAME;
    const lines = new Lines(frameLimit);
    const diagnostics = new TraceLines((place, thread) =>
      this.options.event('error', `The engine broke down at ${place} in the thread ${thread}.`),
    );
    child.stderr.on('data', (chunk: Buffer) => {
      if (this.current !== invocation || invocation.finished) return;
      try {
        for (const frame of diagnostics.accept(chunk)) observe(() => this.options.trace?.(frame));
      } catch {
        observe(() => this.options.trace?.(null));
      }
    });
    child.stderr.on('end', () => {
      if (diagnostics.finish()) observe(() => this.options.trace?.(null));
    });
    child.stderr.on('error', () => {
      observe(() => this.options.trace?.(null));
    });
    child.stdin.on('error', () => {
      if (!invocation.finished && !child.stdin.writableEnded) this.fault(invocation);
    });
    child.on('error', () => {
      this.fault(invocation);
    });
    child.once('exit', () => {
      invocation.timers.add(
        setTimeout(() => {
          invocation.invalid = true;
          child.stdout.destroy();
          child.stderr.destroy();
          child.stdin.destroy();
        }, 1000),
      );
    });
    let said = 'nothing';
    child.stdout.on('data', (chunk: Buffer) => {
      if (invocation.invalid) return;
      try {
        for (const line of lines.accept(chunk)) {
          const frame = object(parseStrict(line, frameLimit));
          if (
            frameLimit > MAX_FRAME &&
            frame['type'] !== 'profiles' &&
            Buffer.byteLength(line) >= MAX_FRAME
          )
            throw new ClientFault('protocol');
          said = typeof frame['type'] === 'string' ? frame['type'] : said;
          this.receive(invocation, frame);
        }
      } catch (error: unknown) {
        const why = error instanceof ClientFault ? error.detail || error.code : 'unexpected';
        observe(() =>
          this.options.event('error', `The app could not read what its engine told: ${mode}, ${said}, ${why}.`.slice(0, 512)),
        );
        this.fault(invocation);
      }
    });
    child.stdout.on('end', () => {
      try {
        lines.finish();
        invocation.ended = true;
      } catch {
        this.fault(invocation);
      }
    });
    child.stdout.on('error', () => {
      this.fault(invocation);
    });
    child.once('close', (code, killedBy) => {
      void this.finish(
        invocation,
        code ??
          (killedBy === 'SIGINT'
            ? 130
            : killedBy === 'SIGTERM'
              ? 143
              : killedBy === 'SIGKILL'
                ? 137
                : 1),
      );
    });
    const config: Record<string, unknown> = { v: 1, type: 'config' };
    if (mode === 'enroll' && input.enrollmentCode !== undefined)
      config['enrollment_code'] = input.enrollmentCode;
    if (input.agentName !== undefined) config['agent_name'] = input.agentName;
    write(child, config, () => {
      this.fault(invocation);
    });
    return completion;
  }

  private arguments(mode: Mode, bootstrap: string, input: RunOptions): string[] {
    if (!modes.includes(mode)) throw new ClientFault('configuration');
    path(bootstrap);
    const keys = [
      'profile',
      'campaignId',
      'expectedCampaignId',
      'expectedJobId',
      'enrollmentCode',
      'agentName',
    ];
    if (
      Object.keys(input).some((key) => !keys.includes(key)) ||
      (input.profile !== undefined && !username(input.profile)) ||
      [input.campaignId, input.expectedCampaignId, input.expectedJobId].some(
        (value) => value !== undefined && !uuid(value),
      ) ||
      (input.agentName !== undefined &&
        (!safeText(input.agentName, 128) ||
          !/^[a-zA-Z0-9][a-zA-Z0-9._ -]*$/.test(input.agentName))) ||
      (input.enrollmentCode !== undefined &&
        (mode !== 'enroll' ||
          typeof input.enrollmentCode !== 'string' ||
          !/^[!-~]{32,256}$/.test(input.enrollmentCode)))
    )
      throw new ClientFault('configuration');
    const movement = mode === 'save-run' || mode === 'restore-run';
    if (
      ((input.profile !== undefined || input.campaignId !== undefined) && mode !== 'run') ||
      (mode === 'retry' &&
        (input.expectedCampaignId === undefined || input.expectedJobId === undefined)) ||
      (movement && input.expectedCampaignId === undefined) ||
      (mode === 'run' &&
        (input.expectedCampaignId !== undefined ||
          (input.expectedJobId !== undefined && input.campaignId === undefined))) ||
      (!movement &&
        mode !== 'retry' &&
        mode !== 'run' &&
        (input.expectedCampaignId !== undefined || input.expectedJobId !== undefined))
    )
      throw new ClientFault('configuration');
    const args = [mode, '--bootstrap', bootstrap];
    for (const [key, option] of [
      ['profile', '--profile'],
      ['campaignId', '--campaign-id'],
      ['expectedCampaignId', '--expected-campaign-id'],
      ['expectedJobId', '--expected-job-id'],
    ] as const) {
      if (input[key] !== undefined) args.push(option, input[key]);
    }
    return args;
  }

  private receive(invocation: Invocation, frame: Record<string, unknown>): void {
    if (this.current !== invocation || invocation.result !== null || frame['v'] !== 1)
      throw new ClientFault('protocol');
    switch (frame['type']) {
      case 'result':
        invocation.result = result(frame, this.options.programs.localPaths);
        return;
      case 'event': {
        const { news, count, ...rest } = frame;
        exact(rest, ['v', 'type', 'level', 'message']);
        if (
          (news === undefined ? count !== undefined : !isNews(news)) ||
          (count !== undefined && !integer(count))
        )
          throw new ClientFault('protocol');
        const level = frame['level'];
        if (level !== 'info' && level !== 'warning' && level !== 'error')
          throw new ClientFault('protocol');
        const message = redact(safeText(frame['message'], 512), this.options.programs.localPaths);
        observe(() => {
          this.options.event(
            level,
            message,
            isNews(news) ? { news, ...(integer(count) ? { count } : {}) } : undefined,
          );
        });
        return;
      }
      case 'photo': {
        if (!campaigns(invocation.mode)) throw new ClientFault('protocol');
        const news = photoNews(frame);
        observe(() => this.options.photo?.(news));
        return;
      }
      case 'pause': {
        if (!campaigns(invocation.mode)) throw new ClientFault('protocol');
        const news = pauseNews(frame);
        observe(() => this.options.pause?.(news));
        return;
      }
      case 'claim_wait': {
        if (!campaigns(invocation.mode)) throw new ClientFault('protocol');
        exact(frame, ['v', 'type', 'reason']);
        const raw = frame['reason'];
        const reason = raw === null ? null : claimWaitReasons.find((value) => value === raw);
        if (reason === undefined) throw new ClientFault('protocol');
        observe(() => this.options.claimWait?.(reason));
        return;
      }
      case 'progress': {
        if (!campaigns(invocation.mode)) throw new ClientFault('protocol');
        exact(frame, ['v', 'type', 'snapshot']);
        if (typeof object(frame['snapshot'])['phase'] !== 'string')
          throw new ClientFault('protocol');
        const value = progress(frame['snapshot']);
        observe(() => {
          this.options.progress(value);
        });
        return;
      }
      case 'processing': {
        if (!campaigns(invocation.mode) && invocation.mode !== 'enroll')
          throw new ClientFault('protocol');
        exact(frame, ['v', 'type', 'snapshot']);
        const snapshot = processing(frame['snapshot']);
        observe(() => this.options.processing?.(snapshot));
        return;
      }
      case 'profiles': {
        if (invocation.mode !== 'profiles' || invocation.catalog !== null)
          throw new ClientFault('protocol');
        const value = catalog(frame);
        if (value.can_save_current && value.recovery === null) throw new ClientFault('protocol');
        for (const selection of [
          ...(value.recovery === null ? [] : [value.recovery]),
          ...value.saved_runs,
        ]) {
          if (typeof selection.disposition !== 'string') throw new ClientFault('protocol');
          if (
            ['retryable_failed', 'cancelled'].includes(selection.disposition) &&
            selection.job_id === null
          )
            throw new ClientFault('protocol', `${selection.disposition} without a job`);
        }
        invocation.catalog = value;
        return;
      }
      case 'request': {
        if (!campaigns(invocation.mode) && !['enroll', 'profiles'].includes(invocation.mode))
          throw new ClientFault('protocol');
        if (typeof frame['op'] !== 'string') throw new ClientFault('protocol');
        const value = request(frame);
        if (
          value.id <= invocation.lastId ||
          (value.op === 'pace_facts'
            ? !campaigns(invocation.mode) && invocation.mode !== 'profiles'
            : invocation.mode === 'profiles') ||
          (invocation.mode === 'enroll' && value.generation !== 0)
        )
          throw new ClientFault('protocol');
        invocation.lastId = value.id;
        void this.handle(invocation, value);
        return;
      }
      default:
        throw new ClientFault('protocol');
    }
  }

  private async handle(invocation: Invocation, value: Request): Promise<void> {
    const reply = (ok: boolean, output: string, rejectedSession = false): void => {
      if (
        this.current !== invocation ||
        invocation.finished ||
        invocation.invalid ||
        invocation.result !== null
      )
        return;
      if (!rejectedSession && value.generation !== 0 && value.generation !== invocation.generation)
        return;
      if (!ok && value.generation !== 0) {
        const code =
          [
            'busy',
            'browser_quarantined',
            'cancelled',
            'timeout',
            'navigation_failed',
            'post_route_refused',
            'processing_failed',
            'stale_session',
            'unavailable',
            'configuration',
          ].find((code) => code === output) ?? 'unclassified';
        observe(() =>
          this.options.event(
            'warning',
            `Browser command refused: op=${value.op}; code=${code}; request=${value.id}; generation=${value.generation}.`,
          ),
        );
      }
      write(
        invocation.child,
        {
          v: 1,
          type: 'response',
          id: value.id,
          generation: value.generation,
          ok,
          ...(ok ? { result: output } : { code: output }),
        },
        () => {
          this.fault(invocation);
        },
      );
    };
    try {
      if (value.generation === 0) {
        if (value.op === 'pace_facts') {
          if (!this.options.paceFacts) throw new ClientFault('unavailable');
          reply(true, await this.options.paceFacts());
          return;
        }
        reply(true, await invocation.processor.request(value, invocation.abort.signal));
        return;
      }
      if (value.op === 'begin') {
        if (invocation.session || value.generation !== invocation.generation + 1) {
          reply(false, 'stale_session', true);
          return;
        }
      } else if (value.op === 'replace') {
        if (
          !invocation.session ||
          value.generation !== invocation.generation + 1 ||
          value.args['previous_generation'] !== invocation.generation
        ) {
          reply(false, 'stale_session', true);
          return;
        }
      } else if (!invocation.session || value.generation !== invocation.generation) {
        reply(false, 'stale_session', true);
        return;
      }
      if (invocation.abort.signal.aborted && value.op !== 'begin' && value.op !== 'close') {
        reply(false, 'cancelled', value.op === 'replace');
        return;
      }
      if (invocation.pendingBrowser !== null) {
        reply(false, 'busy', value.op === 'begin' || value.op === 'replace');
        return;
      }
      const controller = new AbortController();
      invocation.pendingBrowser = controller;
      try {
        const signal =
          value.op === 'close'
            ? controller.signal
            : AbortSignal.any([controller.signal, invocation.abort.signal]);
        const cancellation = value.op === 'begin' ? controller.signal : signal;
        const output = await new Promise<string>((resolve, reject) => {
          let settled = false;
          const finish = (error: ClientFault | null, output = ''): void => {
            if (settled) return;
            settled = true;
            limit.clear();
            cancellation.removeEventListener('abort', cancel);
            if (error !== null) reject(error);
            else resolve(output);
          };
          const cancel = (): void => {
            finish(new ClientFault('cancelled'));
          };
          const limit = new AwakeLimit(value.timeout * 1000, () => {
            finish(new ClientFault('timeout'));
            controller.abort();
          });
          cancellation.addEventListener('abort', cancel, { once: true });
          if (cancellation.aborted) {
            cancel();
            return;
          }
          void Promise.resolve()
            .then(async () => {
              // A logical timeout can reply before the browser finishes its
              // quarantine. Retain that actual task and serialize the next
              // admitted request behind it within the new request's deadline.
              await invocation.browserSettlement;
              if (
                cancellation.aborted ||
                this.current !== invocation ||
                invocation.finished ||
                invocation.invalid ||
                invocation.result !== null
              )
                throw new ClientFault('cancelled');
              const remaining = limit.remaining() / 1000;
              if (remaining <= 0) throw new ClientFault('timeout');
              if (value.op === 'begin') {
                if (invocation.session || value.generation !== invocation.generation + 1)
                  throw new ClientFault('stale_session');
                invocation.generation = value.generation;
                invocation.session = true;
              } else if (value.op === 'replace') {
                if (
                  !invocation.session ||
                  value.generation !== invocation.generation + 1 ||
                  value.args['previous_generation'] !== invocation.generation
                )
                  throw new ClientFault('stale_session');
                invocation.generation = value.generation;
              } else if (!invocation.session || value.generation !== invocation.generation)
                throw new ClientFault('stale_session');
              const work = Promise.resolve().then(() =>
                this.options.browser({ ...value, timeout: remaining }, signal),
              );
              const settlement = work.then(
                () => {},
                () => {},
              );
              invocation.browserSettlement = settlement;
              void settlement.then(() => {
                if (invocation.browserSettlement === settlement)
                  invocation.browserSettlement = null;
              });
              return work;
            })
            .then(
              (output) => {
                if (typeof output !== 'string' || Buffer.byteLength(output) >= MAX_FRAME)
                  finish(new ClientFault('protocol'));
                else finish(null, output);
              },
              (error) => {
                finish(error instanceof ClientFault ? error : new ClientFault('navigation_failed'));
              },
            );
        });
        if (value.op === 'close') invocation.session = false;
        reply(true, output);
      } finally {
        if (invocation.pendingBrowser === controller) invocation.pendingBrowser = null;
      }
    } catch (error) {
      const fault = error instanceof ClientFault ? error : new ClientFault('unavailable');
      if (fault.code === 'protocol') {
        this.fault(invocation);
        return;
      }
      reply(
        false,
        fault.code === 'unavailable' || fault.code === 'configuration'
          ? 'processing_failed'
          : fault.code,
        value.op === 'begin' || value.op === 'replace',
      );
    }
  }

  private interrupt(invocation: Invocation): void {
    if (invocation.finished) return;
    invocation.abort.abort();
    invocation.pendingBrowser?.abort();
    if (invocation.ending) return;
    invocation.ending = true;
    for (const { after, by } of this.options.programs.endings) {
      const end = (): void => {
        if (by !== 'word') signal(invocation.child, by);
        else if (!invocation.invalid && invocation.result === null)
          write(invocation.child, { v: 1, type: 'stop' }, () => this.fault(invocation));
      };
      if (after === 0) end();
      else invocation.timers.add(setTimeout(end, after));
    }
  }
  private fault(invocation: Invocation): void {
    if (this.current !== invocation || invocation.invalid) return;
    invocation.invalid = true;
    if (invocation.finished) return;
    invocation.child.stdin.end();
    this.interrupt(invocation);
  }
  /** The system says that the computer woke. Only work that can span a sleep needs it. */
  woke(): void {
    this.signal(['run', 'retry'], { v: 1, type: 'woke', at: Date.now() });
  }
  /** The app wants to be replaced. The run pauses at the next good place. */
  makeWay(): void {
    this.signal(['run', 'retry'], { v: 1, type: 'make_way' });
  }
  private signal(modes: readonly string[], frame: { v: 1; type: string; at?: number }): void {
    const invocation = this.current;
    if (
      invocation === null ||
      invocation.invalid ||
      invocation.finished ||
      !modes.includes(invocation.mode) ||
      !invocation.child.stdin.writable
    )
      return;
    write(invocation.child, frame, () => {
      this.fault(invocation);
    });
  }
  stop(): Promise<void> {
    const invocation = this.current;
    if (invocation === null) return Promise.resolve();
    invocation.stopped = true;
    this.interrupt(invocation);
    return invocation.completion.then(() => {});
  }
  private async finish(invocation: Invocation, exitCode: number): Promise<void> {
    if (invocation.finished) return;
    invocation.finished = true;
    for (const timer of invocation.timers) clearTimeout(timer);
    invocation.timers.clear();
    invocation.abort.abort();
    invocation.pendingBrowser?.abort();
    await invocation.processor.close();
    const received = invocation.result;
    let final = received;
    let published: Catalog | null = null;
    if (invocation.invalid || !invocation.ended)
      final = failure('The client connection failed validation. Recovery state was preserved.');
    else if (received === null)
      final = failure(
        invocation.stopped
          ? 'Stopped. Resume to reconcile unfinished work.'
          : 'The client exited without a final result. Recovery state was preserved.',
        invocation.stopped ? 'paused' : 'engine_ended',
      );
    else if (exitCode !== 0 && received.ok)
      final = failure('The client did not exit cleanly. Recovery state was preserved.');
    if (
      !invocation.invalid &&
      invocation.ended &&
      received !== null &&
      invocation.mode === 'profiles'
    ) {
      const value = invocation.catalog;
      if (received.ok) {
        if (
          exitCode !== 0 ||
          value === null ||
          Object.keys(received.summary).length !== 1 ||
          received.summary['profiles'] !== value.profiles.length
        ) {
          invocation.invalid = true;
          final = failure('The profile list failed validation. Recovery state was preserved.');
        } else published = value;
      } else if (value !== null) {
        const unavailable =
          value.profiles.length === 0 &&
          !value.can_save_current &&
          (value.recovery === null || value.recovery.disposition === 'needs_attention') &&
          value.saved_runs.every((saved) => saved.disposition === 'needs_attention');
        if (exitCode === 1 && unavailable) published = value;
        else {
          invocation.invalid = true;
          final = failure('The profile list failed validation. Recovery state was preserved.');
        }
      }
    }
    // A run that was done before the word to stop reached it is done.
    if (invocation.stopped && final?.ok && !campaigns(invocation.mode))
      final = failure('Stopped. Resume to reconcile unfinished work.', 'paused');
    if (published !== null && !invocation.stopped) {
      const value = published;
      observe(() => {
        this.options.catalog(value);
      });
    } else published = null;
    if (this.current === invocation) this.current = null;
    invocation.resolve({
      result: final ?? failure('The client needs attention. Recovery state was preserved.'),
      catalog: published,
      exitCode,
      transportValid: !invocation.invalid && invocation.ended,
      stopped: invocation.stopped,
    });
  }
}
