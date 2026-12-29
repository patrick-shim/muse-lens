/** The program that looks at photos. */
import type { ChildProcessWithoutNullStreams } from 'node:child_process';
import { AwakeLimit } from '../base/awake-limit';
import { ClientFault, exact, Lines, object, parseStrict, request, type Request } from '../base/protocol';
import { observe, path, signal, start, write, type Timer } from './pipe';
import type { EngineOptions } from './types';

type ProcessorOptions = Pick<EngineOptions, 'processorPath' | 'resources' | 'cwd' | 'programs'>;
type PendingProcessing = {
  id: number;
  resolve: (value: string) => void;
  reject: (error: ClientFault) => void;
  clean: () => void;
};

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
              : [
                  ...['v', 'type', 'id', 'generation', 'ok', 'code'],
                  ...(Object.hasOwn(frame, 'reason') ? ['reason'] : []),
                ],
          );
          if (frame['ok']) {
            if (typeof frame['result'] !== 'string') throw new ClientFault('protocol');
            this.pending = null;
            pending.clean();
            pending.resolve(frame['result']);
          } else {
            if (
              typeof frame['code'] !== 'string' ||
              !['busy', 'cancelled', 'timeout', 'processing_failed'].includes(frame['code']) ||
              (Object.hasOwn(frame, 'reason') &&
                (typeof frame['reason'] !== 'string' || !/^[a-z0-9_]{1,40}$/.test(frame['reason'])))
            )
              throw new ClientFault('protocol');
            this.pending = null;
            pending.clean();
            pending.reject(
              new ClientFault(
                frame['code'] as 'busy' | 'cancelled' | 'timeout' | 'processing_failed',
                typeof frame['reason'] === 'string' ? frame['reason'] : '',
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
