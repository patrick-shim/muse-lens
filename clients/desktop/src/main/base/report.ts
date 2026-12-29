// The report for whoever looks for a problem. `muselens app report` makes it, so the button and
// the command line give the same file, and the command asks this app through its usual door.
import { execFile } from 'node:child_process';

/** The parts of the report have to answer within less. */
const TIME = 120_000;

export function reporter(command: string, data: string, show: (file: string) => void, failed: (error: unknown, code: string) => void) {
  let making: Promise<boolean> | undefined;
  const make = () =>
    new Promise<boolean>((done) => {
      execFile(command, ['app', '--data', data, '--json', 'report'], { windowsHide: true, timeout: TIME, maxBuffer: 1024 * 1024 }, (error, output) => {
        try {
          if (error) throw error;
          show((JSON.parse(output) as { file: string }).file);
          done(true);
        } catch (problem: unknown) {
          failed(problem, 'report_failed');
          done(false);
        }
      });
    });
  // Asked twice it is made once.
  return () => (making ??= make().finally(() => (making = undefined)));
}
