import type { ComputerOrder, ComputerStands, LastOrder } from '../../../server/generated/web-v1';
import { inEachLanguage } from './language';
import { say } from './say';

/** What a computer can be asked to do from elsewhere: its name, and how it reads until it is done. */
export const ORDERS: Readonly<Record<ComputerOrder, { name: string; icon: 'pause' | 'play' | 'refresh-cw'; waits: string }>> = inEachLanguage(() => ({
  pause: { name: say('Pause'), icon: 'pause', waits: say('Pausing') },
  resume: { name: say('Resume'), icon: 'play', waits: say('Resuming') },
  update: { name: say('Update'), icon: 'refresh-cw', waits: say('Updating') },
}));
/** A newer server or app may know more of them. */
export const isOrder = (order: ComputerOrder) => Object.hasOwn(ORDERS, order);

type Ordered = LastOrder | null | undefined;

/** How it reads while the computer did not do it yet. */
export const orderWaits = (ordered: Ordered) => (ordered?.state === 'waiting' && isOrder(ordered.order) ? ORDERS[ordered.order].waits : undefined);

/** Why it was not done. Nothing about one that was, as the state of the computer tells it. */
export function orderFailed(computer: string, ordered: Ordered) {
  if (!ordered || !isOrder(ordered.order)) return undefined;
  const { name } = ORDERS[ordered.order];
  if (ordered.state === 'refused') return `${say('{computer} could not do this: {name}.', { computer, name })}${ordered.words ? ` ${ordered.words}` : ''}`;
  if (ordered.state === 'unheard') return say('{computer} did not answer, so this was not done: {name}. Check that the app is open there.', { computer, name });
  return undefined;
}

export const STAND_TONES: Readonly<Record<ComputerStands, 'ok' | 'warn' | 'off'>> = { working: 'ok', idle: 'off', resting: 'warn', stopped: 'warn', needs_you: 'warn' };
