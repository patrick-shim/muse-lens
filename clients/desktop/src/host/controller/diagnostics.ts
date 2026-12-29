/** What the work tells: always for the log, and in an extensive record that the owner may switch
 * on. Without either all work goes on the same. */
import { join } from 'node:path';
import type { DesktopState, TraceStatus } from '../base/contracts';
import type { PrivateFiles } from '../base/system';
import { TraceLog, type TraceInput } from '../base/trace';
import type { Traced } from '../base/types';

const deadlineMs = 1500;

export class Diagnostics {
  private readonly traces: TraceLog | null;

  constructor(
    private readonly state: DesktopState,
    files: PrivateFiles,
    paths: { operations: string; resources: string },
    private readonly changed: () => void,
    /** Hears all of it, whether or not the owner wants the extensive record. */
    private readonly told: Traced['trace'] = () => undefined,
  ) {
    let traces: TraceLog | null = null;
    try {
      traces = new TraceLog(
        join(paths.operations, 'tracing'),
        files,
        join(paths.resources, 'trace-contract.json'),
        (status) => this.show(status),
      );
      this.show(traces.status());
    } catch {
      this.unavailable();
    }
    this.traces = traces;
  }
  /** Of the app. The engine's own frames come through `native`. */
  record(input: TraceInput): void {
    this.told(input, 'app');
    this.write((traces) => traces.recordHost(input));
  }
  native(frame: TraceInput | null): void {
    if (frame) this.told(frame, 'engine');
    this.write((traces) => traces.recordNative(frame));
  }
  async configure(enabled: boolean): Promise<boolean> {
    const { traces } = this;
    if (!traces) {
      this.unavailable();
      return false;
    }
    const completed = await this.within(async () => {
      await traces.setEnabled(enabled);
      this.show(traces.status());
    });
    return completed && this.state.tracing.state !== 'unavailable';
  }
  async close(): Promise<void> {
    const { traces } = this;
    if (traces) await this.within(() => traces.close());
  }
  private write(record: (traces: TraceLog) => void): void {
    if (!this.state.preferences.extensiveTracing) return;
    try {
      if (this.traces) record(this.traces);
    } catch {
      this.unavailable();
    }
  }
  private show(status: TraceStatus): void {
    this.state.tracing = {
      enabled: status.enabled,
      state: status.state,
      storedBytes: status.storedBytes,
      limitBytes: status.limitBytes,
      droppedEvents: status.droppedEvents,
      writtenEvents: status.writtenEvents,
    };
    this.changed();
  }
  private unavailable(): void {
    if (
      this.state.tracing.state === 'unavailable' &&
      this.state.tracing.enabled === this.state.preferences.extensiveTracing
    )
      return;
    this.show({
      ...this.state.tracing,
      enabled: this.state.preferences.extensiveTracing,
      state: 'unavailable',
    });
  }
  private async within(work: () => Promise<unknown>): Promise<boolean> {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([
        work(),
        new Promise<never>((_resolve, reject) => {
          timer = setTimeout(() => reject(new Error('Diagnostic operation deadline')), deadlineMs);
        }),
      ]);
      return true;
    } catch {
      this.unavailable();
      return false;
    } finally {
      if (timer) clearTimeout(timer);
    }
  }
}
