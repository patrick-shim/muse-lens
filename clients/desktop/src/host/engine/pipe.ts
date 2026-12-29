/** One program beside the app, and the lines that go to it. */
import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { isAbsolute, normalize } from 'node:path';
import { COMPUTER } from '../base/computer';
import { ClientFault } from '../base/protocol';
import type { Programs } from '../base/system';

export type Timer = ReturnType<typeof setTimeout>;
export const MAX_FRAME = 1_048_576;

export function path(value: string): string {
  if (!isAbsolute(value) || normalize(value) !== value || /[\x00-\x1f\x7f]/.test(value))
    throw new ClientFault('configuration');
  return value;
}
export function start(programs: Programs, executable: string, args: string[], cwd: string): ChildProcessWithoutNullStreams {
  return spawn(executable, args, {
    cwd,
    env: { ...programs.environment(), MUSELENS_HOST_NAME: COMPUTER },
    windowsHide: true,
    stdio: ['pipe', 'pipe', 'pipe'],
  });
}
export function write(child: ChildProcessWithoutNullStreams, frame: unknown, failed: () => void): void {
  const data = Buffer.from(`${JSON.stringify(frame)}\n`);
  if (data.length > MAX_FRAME || child.stdin.destroyed || child.stdin.writableEnded) {
    failed();
    return;
  }
  child.stdin.write(data, (error) => {
    if (error) failed();
  });
}
export function signal(child: ChildProcessWithoutNullStreams | null, name: NodeJS.Signals): void {
  if (child !== null && child.exitCode === null && child.signalCode === null) {
    try {
      child.kill(name);
    } catch {
      /* The close event still owns settlement. */
    }
  }
}
export function observe(action: () => void): void {
  try {
    action();
  } catch {
    /* A presentation observer cannot change campaign authority. */
  }
}
