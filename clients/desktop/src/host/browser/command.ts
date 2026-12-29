/** One command of the engine, with what the page is at now and how its failure is told. */
import type { WebFrameMain } from 'electron';
import type { Request, TraceInput } from '../base/protocol';
import { nativeBoolean, type BrowserCommandFailure, type BrowserCommandRejection } from './facts';
import type { Command, Held } from './held';

export function commandOf(
  on: Held,
  r: Request,
  signal: AbortSignal,
  onFailure: ((facts: BrowserCommandFailure) => void) | undefined,
): Command {
  const c = on.contents,
    epoch = on.document,
    invocation = on.invocation,
    requestId = r.id,
    generation = r.generation,
    op = r.op;
  const failure = (
    reason: BrowserCommandRejection['reason'],
    frame: WebFrameMain | null,
    nativeError: number | null = null,
  ): void => {
    on.traceCommand(r, 'fail', 'warning', {
      reason,
      stale_context:
        c !== on.contents ||
        !on.open ||
        generation !== on.generation ||
        invocation !== on.invocation,
      document_changed: epoch !== on.document,
      ...(nativeError === null ? {} : { native_error: nativeError }),
    });
    if (
      !onFailure ||
      signal.aborted ||
      c !== on.contents ||
      !on.open ||
      generation !== on.generation ||
      invocation !== on.invocation ||
      (op !== 'evaluate' && op !== 'navigate' && op !== 'reload')
    )
      return;
    try {
      const contentsDestroyed = c.isDestroyed();
      onFailure({
        reason,
        op,
        requestId,
        generation,
        invocation,
        document: epoch,
        documentChanged: epoch !== on.document,
        contentsDestroyed,
        frameDestroyed: frame ? nativeBoolean(() => frame.isDestroyed()) : null,
        frameDetached: frame ? nativeBoolean(() => frame.detached) : null,
        loading: contentsDestroyed ? null : nativeBoolean(() => c.isLoadingMainFrame()),
        nativeError,
      });
    } catch {
      /* Observation cannot change the command outcome. */
    }
  };
  return { r, signal, onFailure, c, epoch, invocation, requestId, generation, failure };
}

/** The line about a command in the records of the browser. */
export function traceOf(
  on: Held,
  request: Request,
  event: TraceInput['event'],
  level: TraceInput['level'],
  facts: TraceInput['facts'],
  duration: number | undefined,
): TraceInput {
  const contents = on.contents;
  const loading = contents.isDestroyed()
    ? null
    : nativeBoolean(() => contents.isLoadingMainFrame());
  const response = on.response;
  return {
    v: 1,
    type: 'trace',
    stage: 'browser',
    event,
    level,
    context: {
      request_id: request.id,
      generation: request.generation,
      document: on.document,
      invocation: on.invocation,
    },
    facts: {
      operation: request.op,
      quarantined: on.unsafe,
      ...(loading === null ? {} : { native_loading: loading }),
      ...(response?.contents === contents && response.document === on.document
        ? { http_status: response.status }
        : {}),
      ...facts,
    },
    ...(duration === undefined
      ? {}
      : { duration_ms: Math.max(0, Math.min(86400000, Math.round(duration))) }),
  };
}
