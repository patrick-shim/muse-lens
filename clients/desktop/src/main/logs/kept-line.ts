// A line of the log files on this computer (`app.jsonl`, `captions.jsonl`) as the server takes it.
// Those files may say anything to their owner. What leaves the computer is only what is listed
// here, and only while it looks like a name or a number: no sentence, no path and no address.
import { basename } from 'node:path';
import type { LogLevel } from '../../../../../server/generated/web-v1';
import { cut, lineOf, type LogLine } from './line';

export type KeptLine = { timestamp: string; level: string; fields: Record<string, unknown> };

const LEVELS: Record<string, LogLevel> = { DEBUG: 'debug', INFO: 'info', WARN: 'warn', ERROR: 'error' };
export const levelOf = (level: string): LogLevel => LEVELS[level] ?? 'info';
const EVENT = /^[a-z0-9_]{1,64}$/;
/** What may be told in words. The server knows the same names: `server/crates/logs/src/fields.rs`. */
export const WORDS = new Set([
  'cause', 'choice', 'connection_problem', 'level', 'misfit', 'mode', 'model', 'order', 'phase', 'problem', 'profile', 'reason', 'request',
  'result', 'situation', 'source', 'speed', 'state', 'theme', 'type', 'language', 'until', 'why', 'windows',
]);
export const NUMBERS = new Set([
  'build', 'captioned', 'computer', 'exit_code', 'failed', 'failures', 'judged', 'keep_mb', 'kept', 'lines', 'minutes', 'no_person', 'photo', 'photos',
  'posts_done', 'posts_total', 'saved', 'seconds', 'skipped', 'slot',
]);
export const SWITCHES = new Set(['known_to_server', 'on', 'opens_again']);
const JOB = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;
const PLAIN = /^[\w.:,+-]{1,120}$/;
/** The name of a model may have a maker before it. */
const MODEL = /^[\w.:-]{1,80}(\/[\w.:-]{1,80})?$/;
/** Told by the engine step by step already, there without any sentence. */
const TOLD_ELSEWHERE = new Set(['activity']);

const PLACE = /\(?((?:[A-Za-z]:)?[^\s():]+):(\d+):(\d+)\)?$/;
/** Where an error came from, without what it said and without the folders of the owner. */
function places(text: string): string {
  const found: string[] = [];
  for (const line of text.split('\n')) {
    if (!/^\s+at /.test(line)) continue;
    const [, file, row, column] = PLACE.exec(line.trim().replace(/ \{$/, '')) ?? [];
    if (file) found.push(`${basename(file.replaceAll('\\', '/'))}:${row}:${column}`);
  }
  return cut(found.join('\n'), 2_048);
}
const snake = (name: string) => name.replace(/([a-z0-9])([A-Z])/g, '$1_$2').toLowerCase();
/** The kind of an error: `ENOSPC` tells more than `Error`. */
function kind(text: string): string | undefined {
  const system = /\bcode: '([A-Z][A-Z0-9_]{1,40})'/.exec(text)?.[1];
  const name = system ?? /^(?:Uncaught )?([A-Z][A-Za-z]{0,40}(?:Error|Fault|Exception))\b/.exec(text)?.[1];
  return name && snake(name);
}

export function keptLine({ timestamp, level, fields }: KeptLine, service: 'muselens-app' | 'muselens-captions', version: string): LogLine | undefined {
  const { code, elapsed_ms, result, message, trace_id, ...rest } = fields;
  const at = new Date(timestamp);
  if (typeof code !== 'string' || !EVENT.test(code) || TOLD_ELSEWHERE.has(code) || Number.isNaN(at.getTime())) return undefined;
  const told: LogLine['fields'] = {};
  const facts = typeof result === 'number' ? rest : { ...rest, result };
  for (const [name, value] of Object.entries(facts)) {
    if (typeof value === 'boolean' && SWITCHES.has(name)) told[name] = value;
    else if (typeof value === 'number' && NUMBERS.has(name) && Number.isFinite(value)) told[name] = value;
    else if (typeof value === 'string' && WORDS.has(name) && (name === 'model' ? MODEL : PLAIN).test(value)) told[name] = value;
  }
  const text = level === 'ERROR' && typeof message === 'string' ? message : '';
  const why = text ? kind(text) : undefined;
  const where = text && places(text);
  return lineOf(
    {
      level: levelOf(level),
      service,
      version,
      event: code,
      ...(typeof trace_id === 'string' && JOB.test(trace_id) ? { trace_id } : {}),
      ...(typeof elapsed_ms === 'number' && elapsed_ms >= 0 ? { duration_ms: Math.round(elapsed_ms) } : {}),
      ...(typeof result === 'number' && result >= 100 && result < 600 ? { status_code: result } : {}),
      ...(why ? { error_type: why } : {}),
      ...(where ? { stack_trace: where } : {}),
      fields: told,
    },
    at,
  );
}
