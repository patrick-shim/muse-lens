// How busy this computer is, for the ticker below the menu and for the command line. The
// engine measures. It runs only while somebody can see the ticker, and tells every two seconds.
import { spawn, type ChildProcess } from 'node:child_process';
import { createInterface } from 'node:readline';
import type { MachineReading } from '../../shared/view';

export type MachineNeeds = {
  engine: string;
  /** Its disk is the one that is told about. */
  folder: string;
  /** Windows has to look whether other windows hide this one. macOS tells it by itself. */
  window: () => string | undefined;
  /** A new reading, or nothing any more when other windows hide ours. */
  tell: (reading: MachineReading | undefined) => void;
  failed: (error: unknown) => void;
};

/** Nothing of a line that is not a reading. */
function read(line: string): MachineReading | 'covered' | undefined {
  try {
    const { type, ...reading } = JSON.parse(line) as MachineReading & { type?: string };
    return type === 'machine' ? reading : type === 'covered' ? 'covered' : undefined;
  } catch {
    return undefined;
  }
}

export class Machine {
  readonly #needs: MachineNeeds;
  #child: ChildProcess | undefined;

  constructor(needs: MachineNeeds) {
    this.#needs = needs;
  }

  /** Measures from now on, or no more. */
  watch(on: boolean) {
    if (on === !!this.#child) return;
    if (!on) {
      // The engine ends with its input.
      this.#child?.stdin?.end();
      this.#child = undefined;
      return;
    }
    const window = this.#needs.window();
    const child = this.#run(window ? ['--window', window] : [], (line) => {
      if (this.#child !== child) return;
      const reading = read(line);
      if (reading) this.#needs.tell(reading === 'covered' ? undefined : reading);
    });
    this.#child = child;
    // Without it the ticker shows the work alone. It is tried again when the window comes back.
    child.on('exit', (code) => this.#child === child && this.#needs.failed(new Error(`Measuring ended with ${code}`)));
  }

  /** One reading, whether or not the ticker is seen. */
  once(): Promise<MachineReading | undefined> {
    return new Promise((done) => {
      let found: MachineReading | undefined;
      const child = this.#run(['--once'], (line) => {
        const reading = read(line);
        if (reading && reading !== 'covered') found = reading;
      });
      child.on('error', () => done(undefined));
      child.on('close', () => done(found));
    });
  }

  #run(options: string[], line: (line: string) => void) {
    const { engine, folder, failed } = this.#needs;
    const child = spawn(engine, ['machine', folder, ...options], { windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'] });
    child.on('error', failed);
    child.stdin.on('error', () => undefined);
    createInterface({ input: child.stdout }).on('line', line);
    return child;
  }
}
