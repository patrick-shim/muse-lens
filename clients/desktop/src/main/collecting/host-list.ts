// The host keeps its own list of what can be collected. After a change it is read again once
// nothing runs or waits, as reading it must not touch a wait. Several changes in a row ask once.
import type { Host } from '../../host/base/types';
import { quiet } from './standing';

export class HostList {
  readonly #host: () => Host | undefined;
  /** A profile was changed, here or elsewhere, and the host does not know yet. */
  #stale = false;
  #renewal: ReturnType<typeof setTimeout> | undefined;

  constructor(host: () => Host | undefined) {
    this.#host = host;
  }

  changed() {
    this.#stale = true;
    this.look();
  }

  look() {
    if (!this.#stale) return;
    clearTimeout(this.#renewal);
    if (!quiet(this.#host()?.controller.state)) return;
    this.#renewal = setTimeout(() => {
      const host = this.#host();
      if (!host || !quiet(host.controller.state)) return;
      this.#stale = false;
      void host.controller.execute({ type: 'refresh-profiles' }).then((reply) => {
        // Refused for now, for example while a window of the host is open.
        if (!reply.ok) this.#stale = true;
      });
    }, 1_000);
  }

  close() {
    clearTimeout(this.#renewal);
  }
}
