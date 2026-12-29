// Whether the Instagram session of this app has a login that still counts.
import type { HostState } from '../../host/base/types';

export class Login {
  #kept: boolean | undefined;
  /** Instagram asks for the sign-in, and there was none since. */
  #asked = false;
  #spent = false;

  follow({ run }: HostState) {
    const asks = run.situation === 'sign_in';
    if (asks !== this.#asked) this.#spent = asks;
    this.#asked = asks;
  }

  /** The session has a login, or has none. */
  is(kept: boolean) {
    this.#kept = kept;
    this.#spent = false;
  }

  /** A login that Instagram no longer takes is still kept here for a while. */
  get counts() {
    return this.#kept === undefined ? undefined : this.#kept && !this.#spent;
  }
}
