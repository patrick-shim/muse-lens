/** The engine beside the app: starts it, reads it, and ends it. */
import type { ChildProcessWithoutNullStreams } from 'node:child_process';
import { isNews } from '../../../../ui/src/words';
import { claimWaitReasons } from './contracts';
import { engineArguments } from './engine/arguments';
import { failure, connectingNews, pauseNews, photoNews, redact, result } from './engine/frames';
import type { Invocation } from './engine/invocation';
import { MAX_FRAME, observe, path, signal, start, write } from './engine/pipe';
import { NativeProcessorHost } from './engine/processor';
import { EngineRequests } from './engine/requests';
import { settlement } from './engine/settlement';
import {
  campaigns,
  type EngineOptions,
  type Mode,
  type Outcome,
  type RunOptions,
} from './engine/types';
import { Silence } from './silence';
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
} from './protocol';

/** The engine tells every 20 seconds that its work moves, and no answer it waits for takes longer than one minute. */
const SILENCE = 3 * 60_000;
const MAX_PROFILES_FRAME = 4_194_304;
/** Only validated inherited-pipe frames can issue browser or processing work. */
export class EngineHost {
  private current: Invocation | null = null;
  private readonly requests: EngineRequests;
  constructor(private readonly options: EngineOptions) {
    path(options.enginePath);
    path(options.processorPath);
    path(options.resources);
    path(options.cwd);
    this.requests = new EngineRequests({
      options,
      owns: (invocation) => this.current === invocation,
      fault: (invocation) => this.fault(invocation),
    });
  }
  get busy(): boolean {
    return this.current !== null;
  }

  run(mode: Mode, bootstrap: string, input: RunOptions = {}): Promise<Outcome> {
    if (this.busy) return Promise.reject(new ClientFault('busy'));
    const args = engineArguments(mode, bootstrap, input);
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
      pending: 0,
      browserSettlement: null,
      result: null,
      catalog: null,
      invalid: false,
      ending: false,
      stopped: false,
      ended: false,
      finished: false,
      timers: new Set(),
      silence: new Silence(
        this.options.silence ?? SILENCE,
        () => invocation.pending > 0,
        () => this.hangs(invocation),
      ),
      completion,
      resolve,
    };
    this.current = invocation;
    const frameLimit = mode === 'profiles' ? MAX_PROFILES_FRAME : MAX_FRAME;
    const lines = new Lines(frameLimit);
    const diagnostics = new TraceLines((place, thread) => {
      this.options.event('error', `The engine broke down at ${place} in the thread ${thread}.`);
      observe(() => this.options.panicked?.(place, thread));
    });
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
      invocation.silence.heard();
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
      case 'connecting': {
        if (invocation.mode !== 'enroll') throw new ClientFault('protocol');
        const digits = connectingNews(frame);
        observe(() => this.options.connecting?.(digits));
        return;
      }
      case 'alive':
        exact(frame, ['v', 'type']);
        return;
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
        invocation.pending++;
        void this.requests.handle(invocation, value).finally(() => {
          invocation.pending--;
          invocation.silence.heard();
        });
        return;
      }
      default:
        throw new ClientFault('protocol');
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
  /** It ends like an engine that broke down, and the work goes on from the last saved step. */
  private hangs(invocation: Invocation): void {
    if (invocation.finished) return;
    observe(() => this.options.event('error', 'The engine said nothing for minutes, so the app ended it.'));
    invocation.abort.abort();
    invocation.pendingBrowser?.abort();
    signal(invocation.child, 'SIGKILL');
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
  /** The app wants to be replaced. The run pauses at the next good place. Whether there is one that heard it. */
  makeWay(): boolean {
    return this.signal(['run', 'retry'], { v: 1, type: 'make_way' });
  }
  private signal(modes: readonly string[], frame: { v: 1; type: string; at?: number }): boolean {
    const invocation = this.current;
    if (
      invocation === null ||
      invocation.invalid ||
      invocation.finished ||
      !modes.includes(invocation.mode) ||
      !invocation.child.stdin.writable
    )
      return false;
    write(invocation.child, frame, () => {
      this.fault(invocation);
    });
    return true;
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
    invocation.silence.end();
    invocation.abort.abort();
    invocation.pendingBrowser?.abort();
    await invocation.processor.close();
    let { final, published } = settlement(invocation, exitCode);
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
