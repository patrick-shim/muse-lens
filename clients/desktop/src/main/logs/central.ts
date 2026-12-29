// What this computer tells the log of the server: the app, its engine and the captions, all on
// the same way. Nothing here can fail or keep anybody waiting.
import { join } from 'node:path';
import type { Traced } from '../../host/base/types';
import type { AskServer } from '../server/server-routes';
import type { AppView } from '../../shared/view';
import type { AppSettingValues } from '../server/app-settings';
import { frameLine, panicLine } from './engine-line';
import { Follow } from './follow';
import { keptLine, levelOf, type KeptLine } from './kept-line';
import { reaches, type LogLine } from './line';
import { Outbox } from './outbox';
import { Sender } from './sender';

export class CentralLog implements Traced {
  readonly #outbox: Outbox;
  readonly #captions: Follow;
  #sender: Sender | undefined;
  /** Until they are read all is kept as usual. */
  settings: () => Pick<AppSettingValues, 'send_logs' | 'log_level' | 'log_keep_mb'> = () => ({ send_logs: true, log_level: 'info', log_keep_mb: 20 });

  constructor(
    folder: string,
    readonly version: string,
  ) {
    this.#outbox = new Outbox(join(folder, 'outbox'));
    this.#captions = new Follow(folder, 'captions', join(folder, 'captions-read'), (line) => this.#kept(line, 'muselens-captions'));
  }

  readonly trace: Traced['trace'] = (frame, by) => this.#add(frameLine(frame, by, this.version));
  readonly panicked: Traced['panicked'] = (place, thread) => this.#add(panicLine(place, thread, this.version));
  /** A line that the app wrote into its own file. */
  readonly own = (line: KeptLine) => this.#kept(line, 'muselens-app');

  /** The central log gets lines like this one. While something is wrong with the way there, it does not. */
  readonly has = (level: string) => {
    const { send_logs, log_level } = this.settings();
    return send_logs && !!this.#sender?.arrives && reaches(levelOf(level), log_level);
  };

  start(ask: AskServer) {
    this.#sender = new Sender(this.#outbox, ask, () => this.settings().send_logs);
    this.#sender.start();
    this.#captions.start();
  }
  close() {
    this.#sender?.close();
    this.#captions.close();
    this.#outbox.close();
  }

  get view(): NonNullable<AppView['logs']> {
    const { send_logs: on, log_level: level, log_keep_mb: keep_mb } = this.settings();
    const { bytes, lost } = this.#outbox.state;
    return { on, level, keep_mb, state: this.#sender?.state ?? 'waiting', waiting_bytes: bytes, lost, refused: this.#sender?.refused ?? 0, arrives: on && !!this.#sender?.arrives };
  }

  #add(line: LogLine) {
    const { send_logs, log_level, log_keep_mb } = this.settings();
    if (!send_logs) return;
    this.#outbox.level = log_level;
    this.#outbox.keep = log_keep_mb * 1024 * 1024;
    this.#outbox.add(line);
  }
  #kept(line: KeptLine, service: 'muselens-app' | 'muselens-captions') {
    const told = keptLine(line, service, this.version);
    if (told) this.#add(told);
  }
}
