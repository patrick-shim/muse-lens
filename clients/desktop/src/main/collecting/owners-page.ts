// The page of Instagram as the owner's: lent for a question of Instagram or because they want to
// look, and the sign-in that opens by itself. The work lets go of it first, and goes on afterwards.
import { SIGN_IN } from '../../host/instagram/instagram';
import { isActive } from '../../host/base/run-presentation';
import type { Host } from '../../host/base/types';
import type { AppView, Command, CommandAnswer } from '../../shared/view';
import type { ByHand } from './by-hand';
import type { InTurn } from './in-turn';
import { DONE, nothing, type Orders } from './orders';
import { SignIn } from './sign-in';

export type PageParts = {
  host: () => Host | undefined;
  byHand: ByHand;
  orders: Orders;
  inTurn: InTurn;
  view: () => AppView;
  collects: (command: Command) => Promise<CommandAnswer>;
  /** Asks whether a wait is over sooner. */
  looksAgain: () => Promise<void>;
  changed: () => void;
};

export class OwnersPage {
  readonly #parts: PageParts;
  readonly #signIn = new SignIn();

  constructor(parts: PageParts) {
    this.#parts = parts;
  }

  /** `waited`: the work was about to begin or to go on by itself. */
  async lend(waited: boolean): Promise<CommandAnswer> {
    const { host, byHand, inTurn, orders, changed } = this.#parts;
    const state = host()?.controller.state;
    if (!state) return nothing();
    const works = isActive(state.run) || inTurn.between;
    // A rest runs on, and what follows it waits for the page.
    if (!byHand.begin(works || (waited && !state.run.retryAt))) return nothing();
    if (!works) {
      changed();
      return DONE;
    }
    const answer = inTurn.decided({ type: 'pause' }) ?? (await orders.run({ type: 'pause' }));
    if (!answer.ok) byHand.end();
    changed();
    return answer;
  }

  /** Whether the page that is given back starts the work again. */
  startsWork({ run }: AppView) {
    return this.#parts.byHand.resumes || run.situation === 'check_screen';
  }

  /** The page is the app's again. Work that stood still for it goes on, also after a question of Instagram. */
  async giveBack(): Promise<CommandAnswer> {
    const { orders, view, inTurn, collects, looksAgain, byHand, changed } = this.#parts;
    if (orders.beginning) return nothing();
    // The page is kept until the work has it, or its answer would be taken for a second beginning.
    const resumes = this.startsWork(view());
    if (resumes) inTurn.decided({ type: 'resume' });
    const answer = resumes ? await collects({ type: 'resume' }) : DONE;
    const { looks } = byHand;
    byHand.end();
    if (looks) void looksAgain();
    changed();
    return answer;
  }

  /** Opens the sign-in when the work needs it, and goes on after it or after a check. */
  guide({ run }: AppView) {
    const { host, byHand, orders } = this.#parts;
    // The owner says themselves when they are done with a page that they asked for.
    if (byHand.on || orders.beginning) return;
    const controller = host()?.controller;
    if (!controller) return;
    const needed = run.situation === 'sign_in' ? 'sign_in' : run.situation === 'check_screen' ? 'check' : undefined;
    if (isActive(controller.state.run) && !needed) this.#signIn.works(Date.now());
    if (controller.busy) return;
    const next = this.#signIn.next(needed, controller.state.browser.address);
    if (next === 'open') void controller.execute({ type: 'navigate', address: SIGN_IN });
    if (next === 'go-on') void orders.run({ type: 'resume' });
  }
}
