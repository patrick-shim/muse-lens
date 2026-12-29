/** Answers what the engine asks for: the browser, one photo to look at, or the totals of the pace. */
import { AwakeLimit } from '../base/awake-limit';
import { ClientFault, type Request } from '../base/protocol';
import type { Invocation } from './invocation';
import { MAX_FRAME, observe, write } from './pipe';
import type { EngineOptions } from './types';

/** Every session of the browser has the number after the last one, and only it may ask. */
function fits(invocation: Invocation, value: Request): boolean {
  const { generation, session } = invocation;
  if (value.op === 'begin') return !session && value.generation === generation + 1;
  if (value.op === 'replace')
    return (
      session &&
      value.generation === generation + 1 &&
      value.args['previous_generation'] === generation
    );
  return session && value.generation === generation;
}

export class EngineRequests {
  constructor(
    private readonly host: {
      readonly options: EngineOptions;
      owns(invocation: Invocation): boolean;
      fault(invocation: Invocation): void;
    },
  ) {}
  private open(invocation: Invocation): boolean {
    return (
      this.host.owns(invocation) &&
      !invocation.finished &&
      !invocation.invalid &&
      invocation.result === null
    );
  }
  async handle(invocation: Invocation, value: Request): Promise<void> {
    const reply = (ok: boolean, output: string, rejectedSession = false): void => {
      if (!this.open(invocation)) return;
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
            'other_site',
            'processing_failed',
            'stale_session',
            'unavailable',
            'configuration',
          ].find((code) => code === output) ?? 'unclassified';
        observe(() =>
          this.host.options.event(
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
          this.host.fault(invocation);
        },
      );
    };
    try {
      if (value.generation === 0) {
        if (value.op === 'pace_facts') {
          if (!this.host.options.paceFacts) throw new ClientFault('unavailable');
          reply(true, await this.host.options.paceFacts());
          return;
        }
        reply(true, await invocation.processor.request(value, invocation.abort.signal));
        return;
      }
      if (!fits(invocation, value)) {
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
        const output = await this.browse(invocation, value, controller);
        if (value.op === 'close') invocation.session = false;
        reply(true, output);
      } finally {
        if (invocation.pendingBrowser === controller) invocation.pendingBrowser = null;
      }
    } catch (error) {
      const fault = error instanceof ClientFault ? error : new ClientFault('unavailable');
      if (fault.code === 'protocol') {
        this.host.fault(invocation);
        return;
      }
      if (value.op === 'analyze_image' && fault.code !== 'cancelled') {
        const mime = value.args['declared_mime'];
        const format =
          typeof mime === 'string' && /^image\/[a-z0-9.+-]{1,30}$/.test(mime) ? mime : 'other';
        observe(() =>
          this.host.options.event(
            'warning',
            `Photo check failed: code=${fault.code}; reason=${fault.detail || 'none given'}; format=${format}.`,
          ),
        );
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
  /** One request at a time, within its own time. */
  private browse(
    invocation: Invocation,
    value: Request,
    controller: AbortController,
  ): Promise<string> {
    const signal =
      value.op === 'close'
        ? controller.signal
        : AbortSignal.any([controller.signal, invocation.abort.signal]);
    const cancellation = value.op === 'begin' ? controller.signal : signal;
    return new Promise<string>((resolve, reject) => {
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
          if (cancellation.aborted || !this.open(invocation))
            throw new ClientFault('cancelled');
          const remaining = limit.remaining() / 1000;
          if (remaining <= 0) throw new ClientFault('timeout');
          if (!fits(invocation, value)) throw new ClientFault('stale_session');
          if (value.op === 'begin') invocation.session = true;
          invocation.generation = value.generation;
          const work = Promise.resolve().then(() =>
            this.host.options.browser({ ...value, timeout: remaining }, signal),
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
  }
}
