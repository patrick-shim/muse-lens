// The owner uses the page of Instagram directly: for a question of Instagram that the app does not
// know, or whenever they want to look for themselves. The work stands still meanwhile and nothing
// touches the page. Forgotten, it is given back by itself, so that the work is never held up for long.
import { isActive } from '../../host/base/run-presentation';
import type { Host } from '../../host/base/types';
import type { AppView } from '../../shared/view';

/** So long nobody uses the page before it is given back. */
const FORGOTTEN = 10 * 60_000;

export class ByHand {
  /** `resumes`: work was going on or was to go on by itself, and does so again afterwards. */
  #now: { resumes: boolean; since: number; /** The wait may be over sooner, and is looked at afterwards. */ looks?: true } | undefined;

  get on() {
    return this.#now !== undefined;
  }

  /** What the screen is told: the page is the owner's once the work has let go of it. */
  view(host: Host | undefined): AppView['engine']['byHand'] {
    if (!this.#now || !host) return undefined;
    return isActive(host.controller.state.run) ? 'soon' : 'open';
  }

  /** Whether that is new. */
  begin(resumes: boolean) {
    if (this.#now) return false;
    this.#now = { resumes, since: Date.now() };
    return true;
  }

  /** Whether the work is to go on once the page is given back. */
  get resumes() {
    return this.#now?.resumes ?? false;
  }
  get looks() {
    return this.#now?.looks ?? false;
  }
  looksLater() {
    if (this.#now) this.#now.looks = true;
  }
  end() {
    this.#now = undefined;
  }

  /** The owner paused or stopped the work itself, so it does not go on by itself afterwards. */
  stands() {
    if (this.#now) this.#now.resumes = false;
  }

  /** Whether the page was open for long and nobody used it. */
  forgotten(host: Host, now = Date.now()) {
    if (!this.#now) return false;
    if (this.view(host) === 'soon') this.#now.since = now;
    return now - Math.max(this.#now.since, host.touched?.() ?? 0) > FORGOTTEN;
  }
}
