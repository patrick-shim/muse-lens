// The way through a sign-in or a check of Instagram: the page for a sign-in opens by itself, and
// once the owner is through the work goes on without another click.
import { showsContent, signingIn } from '../../host/instagram/instagram';

/** What the owner has to do on the page of Instagram. */
export type Asked = 'sign_in' | 'check';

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

  /** What to do for the page at this address, while a run stands still because of what is asked. */
  next(needed: Asked | undefined, address: string): 'open' | 'go-on' | undefined {
    this.#since = undefined;
    if (!needed) {
      this.#opened = this.#seen = false;
      return undefined;
    }
    // Whatever its name, a page without posts is one that asks for something.
    if (signingIn(address) || (needed === 'check' && address !== '' && !showsContent(address))) {
      this.#seen = true;
      return undefined;
    }
    if (this.#seen && showsContent(address)) {
      this.#seen = false;
      // Otherwise it would begin and end again and again, and ask Instagram each time.
      if (this.#wentOn && this.#lasted < ENOUGH) return undefined;
      this.#wentOn = true;
      this.#lasted = 0;
      return 'go-on';
    }
    // The page of a check is there already, and another one would lose it.
    if (this.#opened || needed === 'check') return undefined;
    this.#opened = true;
    return 'open';
  }
}
