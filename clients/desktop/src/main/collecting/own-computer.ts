// What the owner changes about this computer at the server: how it is called there, and that it is
// connected at all. Only this app can ask for it here, as it needs the key of this computer.
import type { Host } from '../../host/base/types';
import { requestProblem } from '../../../../../ui/src/words/words';
import type { AppView, Command, CommandAnswer, Feature, ProfileAnswer } from '../../shared/view';
import type { Own } from '../base/own';
import type { AskServer } from '../server/server-routes';
import { problemWords } from './engine-view';
import type { OtherComputers } from './order-computer';
import { DONE, type Orders } from './orders';
import { cutOff, UNCONNECTED } from './refusals';
import type { Said } from './said';

type Parts = {
  ask: AskServer;
  host: () => Host | undefined;
  view: () => AppView;
  can: (feature: Feature) => boolean;
  own: Own;
  orders: Orders;
  said: Said;
  others: OtherComputers;
  /** The server knows something else of the computers now. */
  news: () => Promise<void>;
};

const RUNS = '사진을 받는 중에는 연결을 끊을 수 없습니다. 먼저 일시정지해 주세요.';
const LEFT = '서버와 연결을 끊었습니다. 저장한 사진은 그대로 있습니다. 다시 쓰려면 서버 주소로 연결을 요청하고 서버에서 수락해 주세요.';

export function whyNot({ status, body }: ProfileAnswer): string {
  if (!status) return problemWords('server_lost');
  const code = String((body as { code?: unknown } | null | undefined)?.code);
  const { title, youCan } = requestProblem(status === 401 ? 'app_refused' : code);
  return `${title}. ${youCan}`;
}

/** Answers only what is its own. */
export function changesOwnComputer(command: Command, parts: Parts): Promise<CommandAnswer> | undefined {
  switch (command.type) {
    case 'computer-name':
      return names(command.name, parts);
    case 'disconnect':
      return leaves(parts);
    case 'order-computer':
      return parts.others.order(command.computer, command.order);
    default:
      return undefined;
  }
}

/** Why the server cannot be asked for it now. */
export function stands(feature: Feature, { host, can, said }: Pick<Parts, 'host' | 'can' | 'said'>): CommandAnswer | undefined {
  const controller = host()?.controller;
  if (!controller?.enrolled) return said.refuse(...UNCONNECTED);
  if (controller.state.connection.phase !== 'ready') return said.refuse(cutOff(controller.state));
  return can(feature) ? undefined : said.refuse(problemWords('server_behind'));
}

async function names(name: string, parts: Parts): Promise<CommandAnswer> {
  const { ask, own, said, news } = parts;
  const refused = stands('name_computer', parts);
  if (refused) return refused;
  const answer = await ask({ method: 'PUT', path: '/computers/own/name', body: { name } });
  if (answer.status !== 200) return said.refuse(whyNot(answer));
  const called = (answer.body as { name?: unknown } | null | undefined)?.name;
  own.change({ called: typeof called === 'string' ? called : name });
  await news();
  said.tell(`이 컴퓨터의 이름을 ${own.state.called}(으)로 바꿨습니다.`);
  return DONE;
}

async function leaves(parts: Parts): Promise<CommandAnswer> {
  const { ask, host, view, own, orders, said } = parts;
  if (['working', 'waiting'].includes(view().run.state)) return said.refuse(RUNS);
  const refused = stands('leave_server', parts);
  if (refused) return refused;
  // Before it is asked, or the first look at the closed connection would tell it as a fault.
  own.change({ left: true });
  const answer = await ask({ method: 'POST', path: '/computers/own/disconnect', body: {} });
  // The look tells what holds, also when the answer was lost on its way.
  await orders.run({ type: 'check-connection' });
  await orders.settled();
  const closed = host()?.controller.state.connection.situation === 'connection_refused';
  if (answer.status !== 200 && !closed) {
    own.change({ left: undefined });
    return said.refuse(whyNot(answer));
  }
  said.tell(LEFT);
  return DONE;
}
