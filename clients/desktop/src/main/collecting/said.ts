// What the app tells its owner inside the window beside the work itself, and the way back that
// may go with it.
import type { AppView, CommandAnswer } from '../../shared/view';
import { DONE } from './orders';

export class Said {
  words: string | undefined;
  undo: AppView['undo'];
  readonly #changed: () => void;

  constructor(changed: () => void) {
    this.#changed = changed;
  }

  clear() {
    this.words = this.undo = undefined;
  }

  tell(words: string) {
    this.words = words;
    this.undo = undefined;
    this.#changed();
  }

  /** Says why not, on the screen and to whoever asked. */
  refuse(message: string, code: CommandAnswer['code'] = 'refused'): CommandAnswer {
    this.tell(message);
    return { ok: false, code, message };
  }

  /** The server has taken a setting. `back`: the way back, or what to say when this was it. */
  taken(back: AppView['undo'] | string): CommandAnswer {
    if (typeof back === 'string') this.words = back;
    else if (back) [this.words, this.undo] = [back.words, back];
    this.#changed();
    return DONE;
  }

  /** What the app does by itself does not replace what the owner was told last. */
  async quietly<T>(ask: () => Promise<T>): Promise<T> {
    const { words } = this;
    const answer = await ask();
    this.words = words;
    return answer;
  }
}
