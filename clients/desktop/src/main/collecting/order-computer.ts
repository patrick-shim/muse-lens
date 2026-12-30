// What the owner asks another computer for from here, and what this one is asked for from elsewhere.
import { randomUUID } from 'node:crypto';
import type { ComputerOrder } from '../../../../../server/generated/web-v1';
import { ORDERS, orderFailed } from '../../../../../ui/src/words/orders';
import type { Command, CommandAnswer, ComputerView } from '../../shared/view';
import type { AskServer } from '../server/server-routes';
import { DONE } from './orders';
import type { Said } from './said';
import { inEachLanguage } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

/** What an order is here: the same as a press of the owner. */
export const COMMANDS: Readonly<Record<ComputerOrder, Command>> = {
  pause: { type: 'pause' },
  resume: { type: 'resume' },
  update: { type: 'update-now' },
};

/** Whoever sits here is told why it happened. */
export const ELSEWHERE = inEachLanguage((): Readonly<Record<ComputerOrder, string>> => ({
  pause: say('It was paused on the server screens or on another computer.'),
  resume: say('It continues, as asked on the server screens or on another computer.'),
  update: say('An update was asked for on the server screens or on another computer.'),
}));

type Needs = {
  ask: AskServer;
  said: Said;
  computers: () => readonly ComputerView[] | undefined;
  /** Why the server cannot be asked for it now. */
  refused: () => CommandAnswer | undefined;
  why: (answer: Awaited<ReturnType<AskServer>>) => string;
  /** Asks the server how the computers stand now. */
  news: () => Promise<void>;
};

export class OtherComputers {
  /** Asked from here, and not answered yet. */
  readonly #waiting = new Set<string>();

  constructor(readonly needs: Needs) {}

  async order(computer: string, order: ComputerOrder): Promise<CommandAnswer> {
    const { ask, said, computers, refused, why, news } = this.needs;
    const not = refused();
    if (not) return not;
    const answer = await ask({ method: 'POST', path: `/computers/${computer}/order`, body: { request_id: randomUUID(), order } });
    if (answer.status !== 200) {
      await news();
      return said.refuse(why(answer));
    }
    this.#waiting.add(computer);
    const name = computers()?.find(({ id }) => id === computer)?.name ?? say('that computer');
    said.tell(say('{order} was sent to {computer}. It usually follows within 20 seconds.', { computer: name, order: ORDERS[order].name }));
    await news();
    return DONE;
  }

  /** Call with each news of the computers. One that did not do it says so, wherever the owner looks now. */
  follow() {
    for (const { id, name, ordered } of this.needs.computers() ?? []) {
      if (!this.#waiting.has(id) || ordered?.state === 'waiting') continue;
      this.#waiting.delete(id);
      const failed = orderFailed(name, ordered);
      if (failed) this.needs.said.tell(failed);
    }
  }
}
