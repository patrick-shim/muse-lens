// Changes of the caption computers, one after another: those of the owner, which the server
// hears of, and those that the server has from elsewhere.
import { ticks } from '../../host/base/ticks';
import type { HostState } from '../../host/base/types';
import type { CaptionOffer, CaptionsView, Command, CommandAnswer } from '../../shared/view';
import type { AppSettings } from '../server/app-settings';
import { edited, editOf, offersOf, placeFor, stepsTo, type Edit } from './caption-settings';
import { captionList, keepsCaptions, readsCaptions } from './captions';
import type { Own } from '../base/own';
import { say } from '../../shared/words/say';

const NAME = 'caption_computers';
/** A caption program that is busy or gone is not asked every second. */
const FOLLOWS_AGAIN = 5 * 60_000;

type Parts = {
  settings: AppSettings;
  own: Own;
  /** What the host knows now. */
  state(): HostState | undefined;
  /** The list on the screen now. */
  list(): CaptionsView | undefined;
  /** Asks the host. */
  run(command: Command): Promise<CommandAnswer>;
  /** Says why not, on the screen and to whoever asked. */
  refuse(words: string): CommandAnswer;
  /** Like `run`, without a word to anybody. */
  quietly(command: Command): Promise<CommandAnswer>;
  /** Takes what the server has and sends what it has not, when there is one. */
  sync(): Promise<void>;
  changed(): void;
};

export class CaptionChanges {
  readonly #parts: Parts;
  #last: Promise<unknown> = Promise.resolve();
  #waiting = 0;
  /** Until when the setting is left alone, as this app could not follow it. */
  #followsAgain = 0;
  /** The list as it was before the changes now running, shown until they are done. */
  #held: CaptionsView | undefined;

  constructor(parts: Parts) {
    this.#parts = parts;
  }

  get busy() {
    return this.#waiting > 0;
  }
  get held() {
    return this.#held;
  }
  get #setting() {
    return this.#parts.settings.values[NAME];
  }

  /** What the setting names and this app does not use. */
  offers(state = this.#parts.state()): CaptionOffer[] {
    return state ? offersOf(state, this.#setting) : [];
  }

  /** What the owner asked for here. */
  ask(command: Command): Promise<CommandAnswer> {
    return this.#next(() => this.#run(command));
  }

  async #run(command: Command) {
    const before = structuredClone(this.#parts.state());
    const answer = await this.#parts.run(command);
    const after = this.#parts.state();
    if (answer.ok && before && after && keepsCaptions(command)) await this.#share(editOf(command, before, after));
    return answer;
  }

  name(address: string, name: string) {
    this.#parts.own.name(address, name);
    return this.#next(() => this.#share({ named: address }));
  }

  /** Photos go there from now on. Nothing is done for a computer that is not offered. */
  accept(address: string, model: string): Promise<CommandAnswer | undefined> {
    return this.#next(async () => {
      const state = this.#parts.state();
      const offer = this.offers().find((one) => one.address === address && one.model === model);
      if (!state || !offer) return undefined;
      const slot = placeFor(state, address);
      if (slot === undefined) return this.#parts.refuse(say('Up to three computers can write captions. Remove one from the list and try again.'));
      const { own } = this.#parts;
      const before = own.state.names[address] ?? '';
      if (offer.name) own.name(address, offer.name);
      const answer = await this.#run({ type: 'caption-save', slot, address, model });
      if (!answer.ok) own.name(address, before);
      return answer;
    });
  }

  /** Neither offered nor in the setting any more. */
  async decline(address: string) {
    if (!this.offers().some((offer) => offer.address === address)) return false;
    // One that is used here with another model stays with the model that it has here.
    await this.#next(() => this.#share(this.#uses(address) ? { here: [address] } : { gone: [address] }));
    return true;
  }

  /** What the setting says of the computers here counts here too, whoever changed it. */
  follow() {
    const state = this.#parts.state();
    if (!state || this.#waiting || ticks.now() < this.#followsAgain || !readsCaptions(state)) return;
    // The list from before the server had it, or of an app that begins on this server.
    if (this.#parts.settings.untouched(NAME)) return void this.#next(() => this.#share({}));
    if (!this.#left().length) return;
    void this.#next(async () => {
      for (const step of this.#left())
        if (step.type === 'caption-name') this.#parts.own.name(step.address, step.name);
        else await this.#parts.quietly(step);
      if (this.#left().length) this.#followsAgain = ticks.now() + FOLLOWS_AGAIN;
    });
  }

  #left() {
    const state = this.#parts.state();
    return state ? stepsTo(this.#setting, state, this.#parts.own.state.names) : [];
  }

  #uses(address: string) {
    const state = this.#parts.state();
    return !!state && !!captionList(state)?.computers.some((one) => one.address === address);
  }

  /** The owner's change goes into what the server has now, so nothing that came there meanwhile is lost. */
  async #share(edit: Edit) {
    const { settings, own, sync } = this.#parts;
    await sync();
    const state = this.#parts.state();
    if (!state) return;
    settings.change(NAME, edited(this.#setting, edit, state, own.state.names));
    void sync();
  }

  #next<T>(change: () => Promise<T>): Promise<T> {
    if (this.#waiting++ === 0) this.#held = this.#parts.list();
    this.#parts.changed();
    const done = this.#last.then(change).finally(() => {
      if (--this.#waiting === 0) this.#held = undefined;
      this.#parts.changed();
    });
    this.#last = done.catch(console.error);
    return done;
  }
}
