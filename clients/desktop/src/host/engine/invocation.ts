import type { ChildProcessWithoutNullStreams } from 'node:child_process';
import type { Catalog, Result } from '../base/protocol';
import type { Silence } from '../base/silence';
import type { Timer } from './pipe';
import type { NativeProcessorHost } from './processor';
import type { Mode, Outcome } from './types';

/** One start of the engine, until it is gone. */
export interface Invocation {
  mode: Mode;
  child: ChildProcessWithoutNullStreams;
  processor: NativeProcessorHost;
  abort: AbortController;
  generation: number;
  session: boolean;
  lastId: number;
  pendingBrowser: AbortController | null;
  /** Requests that the engine waits for. */
  pending: number;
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
  silence: Silence;
  completion: Promise<Outcome>;
  resolve: (value: Outcome) => void;
}
