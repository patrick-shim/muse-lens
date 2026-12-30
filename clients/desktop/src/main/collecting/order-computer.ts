// What the owner asks another computer for from here, and what this one is asked for from elsewhere.
import { randomUUID } from 'node:crypto';
import type { ComputerOrder } from '../../../../../server/generated/web-v1';
import { ORDERS, orderFailed } from '../../../../../ui/src/words/orders';
import type { Command, CommandAnswer, ComputerView } from '../../shared/view';
import type { AskServer } from '../server/server-routes';
import { DONE } from './orders';
import type { Said } from './said';

/** What an order is here: the same as a press of the owner. */
export const COMMANDS: Readonly<Record<ComputerOrder, Command>> = {
  pause: { type: 'pause' },
  resume: { type: 'resume' },
  update: { type: 'update-now' },
};

/** Whoever sits here is told why it happened. */
export const ELSEWHERE: Readonly<Record<ComputerOrder, string>> = {
  pause: '서버 화면이나 다른 컴퓨터에서 일시정지했습니다.',
  resume: '서버 화면이나 다른 컴퓨터에서 이어서 하게 했습니다.',
  update: '서버 화면이나 다른 컴퓨터에서 업데이트를 시켰습니다.',
};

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
    const name = computers()?.find(({ id }) => id === computer)?.name ?? '그 컴퓨터';
    said.tell(`${name}에 ${ORDERS[order].name}를 전했습니다. 보통 20초 안에 그대로 합니다.`);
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
