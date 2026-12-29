// One line of the log as the server takes it (`POST /api/v1/logs`), the same for the app, the
// engine and the captions. What a computer is called, and the numbers that stand for a profile
// and a post, are filled in by the server: here a name goes only into `profile` and `shortcode`.
import { randomUUID } from 'node:crypto';
import type { LogLevel, LogLine } from '../../../../../server/generated/web-v1';

export type { LogLine };

/** The system log of the server cuts a longer line. */
export const LINE_BYTES = 7 * 1024;
const PLACES_BYTES = 2 * 1024;
const ORDER: LogLevel[] = ['debug', 'info', 'warn', 'error'];
export const reaches = (level: LogLevel, least: LogLevel) => ORDER.indexOf(level) >= ORDER.indexOf(least);

const size = (value: unknown) => Buffer.byteLength(JSON.stringify(value));

/** The beginning of a text, never with half a letter at its end. */
export function cut(text: string, bytes: number): string {
  const whole = Buffer.from(text);
  if (whole.length <= bytes) return text;
  let end = Math.max(0, bytes);
  while (end > 0 && (whole[end]! & 0xc0) === 0x80) end--;
  return whole.toString('utf8', 0, end);
}

export function lineOf(parts: Omit<LogLine, 'id' | 'timestamp'>, at = new Date()): LogLine {
  const line: LogLine = { id: randomUUID(), timestamp: at.toISOString(), ...parts };
  if (size(line) <= LINE_BYTES) return line;
  const short: LogLine = { ...line, fields: { ...line.fields, truncated: true } };
  if (short.stack_trace) short.stack_trace = cut(short.stack_trace, PLACES_BYTES);
  for (let over = size(short) - LINE_BYTES; over > 0 && short.message; over = size(short) - LINE_BYTES) {
    // Quotes and line ends take more room in the line than in the text.
    const bytes = Buffer.byteLength(short.message);
    short.message = cut(short.message, bytes - Math.ceil((over * bytes) / size(short.message)));
  }
  if (size(short) > LINE_BYTES) short.fields = { truncated: true };
  return short;
}
