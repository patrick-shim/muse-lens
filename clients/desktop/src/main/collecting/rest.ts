// Until when the account rests, as last told. A pause of the work does not end it.
import type { HostState } from '../../host/base/types';
import type { AppView, Step } from '../../shared/view';
import { showBegins } from './refusal';

/** What work does before it is known whether the account still rests. `stop` ends no rest either. */
const BEFORE: readonly Step[] = ['prepare', 'find', 'stop'];

export class Rest {
  #until = 0;
  /** Whether not even a list is read until then, whatever profile is chosen. */
  #asksNothing = false;

  /** Work that begins asks first, and is told of the rest once more. */
  follow({ run }: HostState) {
    if (run.retryAt === undefined) return;
    this.#until = Date.parse(run.retryAt) || 0;
    // At a limit another profile can still have its list read. After a refusal nothing is asked.
    this.#asksNothing = !['pace_limit', 'app_update'].includes(run.waitReason ?? '');
  }

  /** It may end at another time now. */
  over() {
    this.#until = 0;
  }

  tells(view: AppView) {
    const { state, step, pause } = view.run;
    // The work goes on, so the rest is over, or it is told as the rest of this very work.
    if (pause || (step !== undefined && !BEFORE.includes(step))) this.over();
    if ((state === 'paused' || state === 'working') && this.#until > Date.now()) view.run.restsUntil = this.#until;
    showBegins(view, this.#asksNothing ? this.#until : 0);
  }
}
