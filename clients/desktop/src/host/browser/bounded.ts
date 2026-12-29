/** Waiting for a page, which may never answer. */
import type { WebContents } from 'electron';
import { AwakeLimit } from '../base/awake-limit';
import { ClientFault } from '../base/protocol';

export interface Told {
  /** What the page itself said against it. */
  rejected?: ((error: unknown) => void) | undefined;
  /** The time is over, or the work was stopped. */
  beforeInterrupt?: (() => void) | undefined;
  /** For what changes something: it was not confirmed, so nobody knows whether it still happens. */
  uncertain?: () => Promise<void>;
}

export async function bounded<T>(
  promise: Promise<T>,
  seconds: number,
  signal: AbortSignal,
  { rejected, beforeInterrupt, uncertain }: Told,
): Promise<T> {
  if (signal.aborted) throw new ClientFault('cancelled');
  let acknowledged = false,
    limit: AwakeLimit | undefined,
    abort: () => void = () => undefined;
  const interrupted = new Promise<never>((_resolve, reject) => {
    abort = () => reject(new ClientFault('cancelled'));
    signal.addEventListener('abort', abort, { once: true });
    limit = new AwakeLimit(seconds * 1000, () => reject(new ClientFault('timeout')));
  });
  try {
    const value = await Promise.race([
      promise.then((value) => {
        acknowledged = true;
        return value;
      }),
      interrupted,
    ]);
    if (signal.aborted) throw new ClientFault('cancelled');
    return value;
  } catch (error: unknown) {
    if (error instanceof ClientFault && ['timeout', 'cancelled'].includes(error.code)) {
      try {
        beforeInterrupt?.();
      } catch {
        /* Closed diagnostics cannot change the interruption or quarantine. */
      }
    }
    if (!(error instanceof ClientFault)) {
      try {
        rejected?.(error);
      } catch {
        /* Observation cannot replace the original failure or its fuse. */
      }
    }
    if (uncertain && !acknowledged) await uncertain();
    throw error instanceof ClientFault ? error : new ClientFault('navigation_failed');
  } finally {
    limit?.clear();
    signal.removeEventListener('abort', abort);
  }
}

/** Whether `event` came within so many milliseconds. */
export const tells = (c: WebContents, event: 'render-process-gone' | 'destroyed', within: number): Promise<boolean> =>
  new Promise((resolve) => {
    const came = (): void => {
      clearTimeout(timer);
      resolve(true);
    };
    const timer = setTimeout(() => {
      c.removeListener(event as 'destroyed', came);
      resolve(false);
    }, within);
    c.once(event as 'destroyed', came);
  });
