// The way through a sign-in: the page for it opens by itself, and once the owner is through
// the work goes on without another click.
const INSTAGRAM = /^https:\/\/www\.instagram\.com\//;
/** Instagram asks for something on these pages, also when the owner changes the account. */
export const signingIn = (address: string) => /^https:\/\/www\.instagram\.com\/(accounts|challenge)\//.test(address);
export const SIGN_IN = 'https://www.instagram.com/accounts/login/';
/** Work that stood at the same question again before it lasted this long did not get through. */
const ENOUGH = 10 * 60_000;

export class SignIn {
  #opened = false;
  #seen = false;
  #wentOn = false;
  /** How long the last work lasted, and since when the present one does. */
  #lasted = 0;
  #since: number | undefined;

  /** The work goes on, by itself or because the owner said so. */
  works(now: number) {
    this.#since ??= now;
    this.#lasted = now - this.#since;
    this.#opened = this.#seen = false;
  }

  /** What to do for the page at this address, while a run stands still because of the sign-in. */
  next(needed: boolean, address: string): 'open' | 'go-on' | undefined {
    this.#since = undefined;
    if (!needed) {
      this.#opened = this.#seen = false;
      return undefined;
    }
    if (signingIn(address)) {
      this.#seen = true;
      return undefined;
    }
    if (this.#seen && INSTAGRAM.test(address)) {
      this.#seen = false;
      // Otherwise it would begin and end again and again, and ask Instagram each time.
      if (this.#wentOn && this.#lasted < ENOUGH) return undefined;
      this.#wentOn = true;
      this.#lasted = 0;
      return 'go-on';
    }
    if (this.#opened) return undefined;
    this.#opened = true;
    return 'open';
  }
}
