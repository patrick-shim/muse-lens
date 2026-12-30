// How the profiles that a computer collects from by itself are told.
import type { ChosenOfComputer, Every } from '../../../../server/generated/web-v1';
import { monthDay } from '../../../../ui/src/words/format';
import { otherName } from '../../../../ui/src/words/computer-names';
import { inEachLanguage } from '../../../../ui/src/words/language';
import type { AppView, Command, ScheduleView } from './view';
import { say } from './words/say';

export const EVERY = inEachLanguage((): readonly { value: Every; label: string }[] => [
  { value: 'week', label: say('Every week') },
  { value: 'two_weeks', label: say('Every 2 weeks') },
  { value: 'month', label: say('Every month') },
]);

/** When it is their turn. The server counts the days. */
export function turnNote({ due, late, due_at, profiles }: ChosenOfComputer, now: string): string {
  const day = monthDay(new Date(due_at));
  const left = say('{profiles} left', { profiles: profiles.filter((profile) => profile.left).length });
  if (late) return say('not collected since {day}, so the collection of all does it', { day });
  if (due) return say('due {day}, {left}', { day: day === monthDay(new Date(now)) ? say('since today') : say('since {day}', { day }), left });
  return say('next on {day}', { day });
}

/** Where a profile is that cannot be had here. Without `set` it is collected there now. */
export const placeOf = ({ computer, own, set }: { computer: string; own?: boolean; set?: number | null }) =>
  set == null ? say('{computer} is collecting it right now', { computer }) : own ? say('It is in set {set} of this computer', { set }) : say('It is in set {set} of {computer}', { computer, set });

/** Who else has this profile, so that it cannot be picked to be received now. A set of this computer is no hindrance. */
export function heldFromNow({ mine, others, picked }: ScheduleView, name: string): { username: string; computer: string; set?: number } | undefined {
  const has = ({ profiles }: ChosenOfComputer) => profiles.some(({ username }) => username === name);
  if (mine.some(has)) return undefined;
  const one = others.find((other) => !other.removed && has(other));
  if (one) return { username: name, computer: one.name, set: one.set };
  const now = picked?.find(({ silent, profiles }) => !silent && profiles.includes(name));
  return now && { username: name, computer: now.name };
}

/** Where a profile is that cannot be chosen: to be received now, or for that set, which may be one of another computer. */
export function placeElsewhere(schedule: ScheduleView, name: string, to?: { number: number; of?: { computer: string } | undefined }, coming: readonly string[] = []): string | undefined {
  if (!to) {
    const held = heldFromNow(schedule, name);
    return held && `${held.computer}, ${held.set === undefined ? fromNow() : setName(held.set)}`;
  }
  const has = ({ profiles }: ChosenOfComputer) => profiles.some(({ username }) => username === name);
  const here = (one: ChosenOfComputer) => schedule.mine.includes(one);
  const same = (one: ChosenOfComputer) => one.set === to.number && (to.of ? one.computer === to.of.computer : here(one));
  const set = [...schedule.mine, ...schedule.others].find((one) => !one.removed && !same(one) && has(one));
  if (set) return here(set) ? (to.of ? say('{set} of this computer', { set: setName(set.set) }) : setName(set.set)) : `${set.name}, ${setName(set.set)}`;
  const now = schedule.picked?.find(({ computer, silent, profiles }) => !silent && computer !== to.of?.computer && profiles.includes(name));
  if (now) return `${now.name}, ${fromNow()}`;
  return to.of && coming.includes(name) ? say('this computer, {what}', { what: fromNow() }) : undefined;
}

/** The number of the next set of this computer, if it can have one more. */
export const freeSet = ({ mine, sets }: ScheduleView) => Array.from({ length: sets }, (_, at) => at + 1).find((number) => !mine.some(({ set }) => set === number));

const setName = (set: number) => say('Set {number}', { number: set });
/** How a profile stands on the card. */
export const STATES = inEachLanguage(() => ({ collecting: say('Collecting now'), resting: say('Resting'), waiting: say('Waiting for its turn'), ended: say('Done'), skipped: say('Skipped'), silent: say('No news') }));
type State = keyof typeof STATES;
/** These are free for others. */
const FREE: readonly (State | undefined)[] = ['ended', 'skipped', 'silent'];
type Mine = { name: string; state?: State | undefined; /** Other computers that have it as well. */ also: readonly string[] };
/** What one computer has for one reason: a set with its rhythm, or picked to be received now. */
export type Part = { note: string; set?: { number: number; every: string; turn: string }; profiles: readonly Mine[] };
/** `gone`: it was disconnected, and its profiles are free. `quiet`: nothing was heard of it for days. */
export type Share = { computer: string; name: string; here: boolean; gone?: boolean; quiet?: string; parts: readonly Part[] };
const fromNow = () => say('Collecting right now');

/** What each computer has: this one first, and each of them once. `here`: what this one is called. */
export function shares({ schedule, engine: { chosen }, run, directory }: Pick<AppView, 'schedule' | 'engine' | 'run' | 'directory'>, here: string): readonly Share[] {
  if (!schedule) return [];
  const all = new Map<string, { computer: string; name: string; here: boolean; gone?: boolean; quiet?: string; parts: (Omit<Part, 'profiles'> & { profiles: Omit<Mine, 'also'>[] })[] }>();
  const { mine: sets, others, picked = [], now } = schedule;
  const mine = sets[0]?.computer ?? '';
  const of = (computer: string, name: string) => {
    const share = all.get(computer) ?? { computer, name: computer === mine ? here : name, here: computer === mine, parts: [] };
    all.set(computer, share);
    return share;
  };
  /** Whether it is collected from there at this moment. */
  const going = (share: { here: boolean; name: string }, name: string): State | undefined => {
    if (share.here) return run.profile !== name ? undefined : run.state === 'working' ? 'collecting' : run.state === 'waiting' ? 'resting' : undefined;
    const work = directory?.find(({ username }) => username === name)?.work;
    return work && !work.waiting && work.computer && [work.computer, otherName(work.computer)].includes(share.name) ? 'collecting' : undefined;
  };
  // This one is always told, also with nothing.
  of(mine, here);
  for (const plan of [...sets, ...others]) {
    // An earlier server cannot give away what a removed one has.
    if ((plan.removed && !plan.away) || !plan.profiles.length) continue;
    const share = of(plan.computer, plan.name);
    if (plan.removed) share.gone = true;
    else if (plan.silent) share.quiet = plan.last_seen ? say('No news since {day}', { day: monthDay(new Date(plan.last_seen)) }) : say('No news yet');
    share.parts.push({
      note: setName(plan.set),
      set: { number: plan.set, every: EVERY.find(({ value }) => value === plan.every)?.label ?? say('Again and again'), turn: turnNote(plan, now) },
      profiles: plan.profiles.map(({ username: name, left }) => ({ name, state: going(share, name) ?? (!plan.due ? undefined : left ? 'waiting' : 'ended') })),
    });
  }
  const ended = (name: string): State | undefined => (chosen?.left.includes(name) ? undefined : chosen?.missed.includes(name) ? 'skipped' : 'ended');
  for (const { computer, name, profiles, silent } of [{ computer: mine, name: here, profiles: chosen?.over ? [] : (chosen?.names ?? []), silent: false }, ...picked]) {
    // Those of its rhythm are told with it.
    const more = profiles.filter((one) => !all.get(computer)?.parts.some((part) => part.profiles.some((had) => had.name === one)));
    if (!more.length) continue;
    const share = of(computer, name);
    share.parts.push({ note: fromNow(), profiles: more.map((name) => ({ name, state: (share.here ? ended(name) : undefined) ?? going(share, name) ?? (silent ? 'silent' : 'waiting') })) });
  }
  const list = [...all.values()].sort((a, b) => Number(b.here) - Number(a.here));
  const has = ({ gone, parts }: (typeof list)[number], name: string) => !gone && parts.some(({ profiles }) => profiles.some((one) => one.name === name && !FREE.includes(one.state)));
  return list.map((share) => ({
    ...share,
    parts: share.parts.map((part) => ({
      ...part,
      profiles: part.profiles.map((one) => ({ ...one, also: has(share, one.name) ? list.filter((other) => other !== share && has(other, one.name)).map(({ name }) => name) : [] })),
    })),
  }));
}

type Holder = { computer: string; name: string; here: boolean; note: string };
/** Which computers have a profile, by its name. Each of them once. */
export function holders(all: readonly Share[]): ReadonlyMap<string, readonly Holder[]> {
  const by = new Map<string, Holder[]>();
  for (const { computer, name, here, gone, parts } of all)
    for (const { note, profiles } of gone ? [] : parts)
      for (const one of profiles) if (!FREE.includes(one.state)) by.set(one.name, [...(by.get(one.name) ?? []), { computer, name, here, note }]);
  return by;
}

/** What takes a profile out of one place on the card. Nothing: it can only be done on that computer. */
export function without({ schedule, engine: { chosen } }: Pick<AppView, 'schedule' | 'engine'>, { computer, here }: Share, { set }: Part, name: string): Extract<Command, { type: 'schedule' | 'change-chosen' }> | undefined {
  if (!set) {
    const left = here ? [...(chosen?.left ?? [])] : [];
    return left.includes(name) ? { type: 'change-chosen', names: left.filter((one) => one !== name), was: left } : undefined;
  }
  const plan = setOf(schedule, computer, here, set.number);
  if (!plan) return undefined;
  const names = plan.profiles.map(({ username }) => username);
  return { type: 'schedule', names: names.filter((one) => one !== name), every: plan.every, set: plan.set, ...(here ? {} : { computer }), was: { names, every: plan.every } };
}
/** A set on the card, if it can be changed here. */
export const setOf = (schedule: ScheduleView | undefined, computer: string, here: boolean, number: number) =>
  here ? schedule?.mine.find(({ set }) => set === number) : schedule?.others.find((one) => schedule.anywhere && !one.removed && one.computer === computer && one.set === number);
/** All the places where a profile is and is not done, for the owner to say which one it leaves. */
export const placesOf = (all: readonly Share[], name: string) =>
  all.flatMap((share) => (share.gone ? [] : share.parts.filter(({ profiles }) => profiles.some((one) => one.name === name && !FREE.includes(one.state))).map((part) => ({ share, part }))));
