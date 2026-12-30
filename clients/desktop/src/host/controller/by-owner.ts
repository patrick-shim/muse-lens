/** What the owner does with the browser itself: opens an address, or signs in with another account. */
import { dialog } from 'electron';
import type { BrowserWindow } from 'electron';
import type { CommandReply, DesktopState } from '../base/contracts';
import { ClientFault } from '../base/protocol';
import { isActive } from '../base/run-presentation';
import type { BrowserHost } from '../browser/browser';
import type { Telling } from './telling';
import type { Waiting } from './waiting';
import { say } from '../../shared/words/say';

export interface ByOwnerParts {
  readonly state: DesktopState;
  readonly browser: BrowserHost;
  readonly window: BrowserWindow;
  readonly waiting: Waiting;
  readonly telling: Telling;
  closing(): boolean;
  /** Fails while something else is done. */
  available(): void;
  message(error: unknown): string;
}

export class ByOwner {
  private task: Promise<unknown> | null = null;
  /** The owner is asked, and may take as long as they want. */
  private asks = false;

  constructor(private readonly parts: ByOwnerParts) {}

  get busy(): boolean {
    return this.task !== null;
  }
  /** Busy with the page itself, and not with a question. */
  get works(): boolean {
    return this.task !== null && !this.asks;
  }
  async settled(): Promise<void> {
    if (this.task) await this.task;
  }

  navigate(address: string): void {
    const { state, browser, waiting, telling, message } = this.parts;
    waiting.interrupt();
    const task = browser.navigate(address);
    this.task = task;
    void task
      .catch((error) => {
        state.browser.message = message(error);
        telling.stage = 'browser';
        telling.event('warning', message(error));
      })
      .finally(() => this.done(task));
  }

  /** `confirmed` when the owner agreed to it before. */
  async switchAccount(confirmed: boolean): Promise<CommandReply> {
    const { state, browser, waiting, telling, closing } = this.parts;
    if (isActive(state.run)) throw new ClientFault('busy');
    if (waiting.current)
      return {
        ok: false,
        message: 'Cancel automatic resume before switching Instagram accounts.',
      };
    return this.alone(async () => {
      const agreed = confirmed || (await this.agrees());
      if (closing()) throw new ClientFault('cancelled');
      if (!agreed) return { ok: true, message: 'Account switch cancelled' };
      telling.emit();
      await browser.switchInstagramAccount();
      return { ok: true, message: 'Sign in to Instagram with the account you want to use' };
    });
  }

  private async agrees(): Promise<boolean> {
    this.asks = true;
    try {
      const { response } = await dialog.showMessageBox(this.parts.window, {
        type: 'question',
        title: say('Change the Instagram account'),
        message: say('Sign out of the current account?'),
        detail:
          say('You can then sign in with another account. The connection to the server and the work to continue with stay as they are.'),
        buttons: [say('Not now'), say('Change account')],
        defaultId: 0,
        cancelId: 0,
        noLink: true,
      });
      return response === 1;
    } finally {
      this.asks = false;
    }
  }

  private async alone<T>(work: () => Promise<T>): Promise<T> {
    this.parts.available();
    if (this.parts.closing()) throw new ClientFault('cancelled');
    this.parts.waiting.interrupt();
    const task = work();
    this.task = task;
    try {
      return await task;
    } finally {
      this.done(task);
    }
  }

  private done(task: Promise<unknown>): void {
    if (this.task === task) this.task = null;
    this.parts.telling.emit();
  }
}
