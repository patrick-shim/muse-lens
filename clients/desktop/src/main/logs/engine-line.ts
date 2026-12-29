// What the engine and the host tell while they work, as lines of the log. The names in them come
// from `clients/shared/Resources/trace-contract.json`, so no free text and no address gets here.
import type { TraceInput } from '../../host/base/protocol';
import { lineOf, type LogLine } from './line';

export type Teller = 'engine' | 'app';
const LEVELS = { info: 'info', warning: 'warn', error: 'error' } as const;

/** A step that only begins is told again when it ends, and the page is asked many times a minute. */
const detail = ({ level, event, stage }: TraceInput) => level === 'info' && (event === 'begin' || stage === 'browser');

export function frameLine(frame: TraceInput, by: Teller, version: string): LogLine {
  // The number of a request to the page is another thing than the `request_id` of the server.
  const { job_id, mutation_id, request_id: page_request, ...context } = frame.context;
  const { http_status, ...facts } = frame.facts;
  const fields: LogLine['fields'] = { ...context, ...facts, ...(page_request === undefined ? {} : { page_request }) };
  const wrong = frame.level === 'info' ? undefined : (facts['kind'] ?? facts['reason']);
  return lineOf({
    level: detail(frame) ? 'debug' : LEVELS[frame.level],
    service: by === 'engine' ? 'muselens-engine' : 'muselens-app',
    version,
    event: `${frame.stage}_${frame.event}`,
    ...(job_id === undefined ? {} : { trace_id: String(job_id) }),
    ...(mutation_id === undefined ? {} : { request_id: String(mutation_id) }),
    ...(frame.duration_ms === undefined ? {} : { duration_ms: frame.duration_ms }),
    ...(typeof http_status === 'number' ? { status_code: http_status } : {}),
    ...(typeof wrong === 'string' ? { error_type: wrong } : {}),
    fields,
  });
}

/** The engine broke down: where, and in which thread. */
export const panicLine = (place: string, thread: string, version: string) =>
  lineOf({ level: 'error', service: 'muselens-engine', version, event: 'panic', error_type: 'panic', stack_trace: place, fields: { thread } });
