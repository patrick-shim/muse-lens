import type { ComputerOrder, ComputerStands, LastOrder } from '../../../server/generated/web-v1';

/** What a computer can be asked to do from elsewhere: its name, and how it reads until it is done. */
export const ORDERS: Readonly<Record<ComputerOrder, { name: string; icon: 'pause' | 'play' | 'refresh-cw'; waits: string }>> = {
  pause: { name: '일시정지', icon: 'pause', waits: '일시정지하는 중' },
  resume: { name: '이어서 하기', icon: 'play', waits: '이어서 하는 중' },
  update: { name: '업데이트', icon: 'refresh-cw', waits: '업데이트하는 중' },
};
/** A newer server or app may know more of them. */
export const isOrder = (order: ComputerOrder) => Object.hasOwn(ORDERS, order);

type Ordered = LastOrder | null | undefined;

/** How it reads while the computer did not do it yet. */
export const orderWaits = (ordered: Ordered) => (ordered?.state === 'waiting' && isOrder(ordered.order) ? ORDERS[ordered.order].waits : undefined);

/** Why it was not done. Nothing about one that was, as the state of the computer tells it. */
export function orderFailed(computer: string, ordered: Ordered) {
  if (!ordered || !isOrder(ordered.order)) return undefined;
  const { name } = ORDERS[ordered.order];
  if (ordered.state === 'refused') return `${computer}에서 ${name}를 하지 못했습니다.${ordered.words ? ` ${ordered.words}` : ''}`;
  if (ordered.state === 'unheard') return `${computer}의 답이 없어 ${name}를 하지 않았습니다. 앱이 켜져 있는지 확인해 주세요.`;
  return undefined;
}

export const STAND_TONES: Readonly<Record<ComputerStands, 'ok' | 'warn' | 'off'>> = { working: 'ok', idle: 'off', resting: 'warn', stopped: 'warn', needs_you: 'warn' };
