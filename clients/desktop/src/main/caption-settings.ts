// The caption computers of this app as the setting that the server keeps, and that setting as
// requests of this app. Its limit, order and names are followed by themselves. Another computer
// or another model is only offered: photos go there once the owner here agreed. Pure.
import type { CaptionComputers } from '../../../../server/generated/web-v1';
import type { HostState } from '../host/types';
import type { CaptionOffer, Command } from '../shared/view';
import { captionList, isThisComputer } from './captions';
import { isFields } from './small-file';

type Computer = CaptionComputers['computers'][number];
/** What the server takes at most. */
const NAME = 40;
const MOST = 8;
const shortened = (name = '') => [...name.replace(/\p{Cc}/gu, '')].slice(0, NAME).join('');

/** What every request reads. Whether an address may be used is asked again when it is saved. */
export function isCaptionComputers(value: unknown): value is CaptionComputers {
  if (!isFields(value)) return false;
  const { computers, mode, order, limit } = value;
  return (
    Array.isArray(computers) &&
    computers.every((one) => isFields(one) && [one.name, one.address, one.model].every((text) => typeof text === 'string')) &&
    ['auto', 'own', 'chosen'].includes(mode as string) &&
    Array.isArray(order) &&
    order.every((address) => typeof address === 'string') &&
    (limit === null || Number.isInteger(limit))
  );
}

/** What the setting names and this app does not use yet. */
export function offersOf(state: HostState, { computers }: CaptionComputers): CaptionOffer[] {
  const here = captionList(state)?.computers ?? [];
  return computers.flatMap(({ name, address, model }) => {
    const known = here.find((one) => one.address === address);
    return known?.model === model ? [] : [{ name: isThisComputer(address) ? '' : name, address, model, changed: !!known }];
  });
}

/** What the owner did here: the addresses that now count as they are here, and those that are gone. */
export type Edit = { list?: 'limit' | 'choice'; named?: string; here?: string[]; gone?: string[] };

/** What a request changed, by the lists before and after it. */
export function editOf(command: Command, before: HostState, after: HostState): Edit {
  if (command.type === 'caption-limit') return { list: 'limit' };
  if (command.type === 'caption-choice') return { list: 'choice' };
  const [old, now] = [before, after].map((state) => captionList(state)?.computers ?? []);
  return {
    here: now!.filter(({ address, model }) => !old!.some((one) => one.address === address && one.model === model)).map(({ address }) => address),
    gone: old!.filter(({ address }) => !now!.some((one) => one.address === address)).map(({ address }) => address),
  };
}

/** The setting after a change here. What was not touched stays, so nothing that is offered or still to be followed is lost. */
export function edited(setting: CaptionComputers, { list, named, here = [], gone = [] }: Edit, state: HostState, names: Readonly<Record<string, string>>): CaptionComputers {
  const local = captionList(state);
  const mine = (local?.computers ?? []).map(({ address, model }): Computer => ({ name: isThisComputer(address) ? '' : shortened(names[address]), address, model }));
  const known = (address: string) => mine.some((one) => one.address === address);
  // An empty list decides nothing, so the one from here begins it.
  if (!setting.computers.length) return local ? { computers: mine, mode: local.mode, order: local.order, limit: local.limit } : setting;
  const name = named && !isThisComputer(named) ? shortened(names[named]) : '';
  const others = setting.computers.filter(({ address }) => !gone.includes(address) && !here.includes(address)).map((one) => (one.address === named ? { ...one, name } : one));
  const added = mine.filter(({ address }) => !others.some((one) => one.address === address));
  const all = [...others.filter(({ address }) => known(address)), ...added, ...others.filter(({ address }) => !known(address))].slice(0, MOST);
  const choice = local && list === 'choice' ? { mode: local.mode, order: [...local.order, ...setting.order.filter((address) => !known(address))] } : setting;
  return {
    computers: all,
    mode: choice.mode,
    order: choice.order.filter((address) => all.some((one) => one.address === address)),
    limit: local && list === 'limit' ? local.limit : setting.limit,
  };
}

/** The requests that bring this app to the setting, without a computer that is only offered. */
export function stepsTo(setting: CaptionComputers, state: HostState, names: Readonly<Record<string, string>>): Command[] {
  const list = captionList(state);
  if (!list || !setting.computers.length) return [];
  const steps: Command[] = [];
  const here = (address: string) => list.computers.find((one) => one.address === address);
  // Without a name nobody gave one. This computer is another one in each app.
  for (const { address, name } of setting.computers)
    if (name && here(address) && !isThisComputer(address) && shortened(names[address]) !== name) steps.push({ type: 'caption-name', address, name });
  if (setting.limit !== list.limit) steps.push({ type: 'caption-limit', seconds: setting.limit });
  const order = setting.mode === 'chosen' ? setting.order.flatMap((address) => here(address) ?? []) : [];
  const same = setting.mode === list.mode && order.map(({ address }) => address).join() === list.order.join();
  if (!same && (setting.mode !== 'chosen' || order.length)) steps.push({ type: 'caption-choice', mode: setting.mode, order: order.map(({ slot }) => slot) });
  return steps;
}

/** Where an offered computer goes: in its own place, or in the first free one. */
export function placeFor(state: HostState, address: string): number | undefined {
  const list = captionList(state);
  return list ? (list.computers.find((one) => one.address === address)?.slot ?? list.free[0]) : 0;
}
