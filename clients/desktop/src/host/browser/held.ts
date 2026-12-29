/** What the page is at while the engine works in it. The commands read and change it. */
import type { WebContents, WebFrameMain } from 'electron';
import type { DesktopState } from '../base/contracts';
import type { Request, TraceInput } from '../base/protocol';
import type { NavigationRateLimitObserver } from '../instagram/rate-limit-response';
import type { BrowserCommandFailure, BrowserCommandRejection } from './facts';

export abstract class Held {
  generation = 0;
  open = false;
  selectedProfile: string | null = null;
  document = 0;
  invocation = 0;
  response: {
    contents: WebContents;
    document: number;
    invocation: number;
    generation: number;
    url: string;
    status: number;
  } | null = null;
  rateLimitObserver: NavigationRateLimitObserver | null = null;
  managedRateLimitDocument: number | null = null;
  loadObservation: symbol | null = null;
  pendingLoadObservation: (() => void) | null = null;
  unsafe = false;
  abstract get contents(): WebContents;
  abstract readonly changed: (patch: Partial<DesktopState['browser']>) => void;
  /** Waits for what a command began. A change that is not confirmed ends its page. */
  abstract bounded<T>(
    promise: Promise<T>,
    seconds: number,
    signal: AbortSignal,
    mutation: boolean,
    rejected?: (error: unknown) => void,
    beforeInterrupt?: () => void,
  ): Promise<T>;
  abstract traceCommand(
    request: Request,
    event: TraceInput['event'],
    level: TraceInput['level'],
    facts: TraceInput['facts'],
    duration?: number,
  ): void;
}

/** One command, with what the page was at when it began. */
export interface Command {
  r: Request;
  signal: AbortSignal;
  onFailure: ((facts: BrowserCommandFailure) => void) | undefined;
  c: WebContents;
  epoch: number;
  invocation: number;
  requestId: Request['id'];
  generation: Request['generation'];
  failure(
    reason: BrowserCommandRejection['reason'],
    frame: WebFrameMain | null,
    nativeError?: number | null,
  ): void;
}
