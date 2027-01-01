// The profiles that this computer collects from by itself, again and again. The server keeps
// which computer has which of them and says when their turn comes: `server/crates/core/src/collection/chosen.rs`.
import type { Chosen, ChosenChange, Profile } from '../../../../../server/generated/web-v1';
import { REFUSALS, TRIALS } from '../../../../../ui/src/words/situations';
import { heldFromNow, placeOf } from '../../shared/schedule-words';
import type { Command, ProfileAnswer, ScheduleView } from '../../shared/view';
import { otherName } from '../../../../../ui/src/words/computer-names';
import { failedHere } from '../server/directory';
import type { AskServer } from '../server/server-routes';
import { say } from '../../shared/words/say';

/** Another computer may have taken some of them, and the time goes on. The owner may look at both. */
const EVERY = 20_000;
/** The server forgets what is not said for days. */
const REMIND = 3_600_000;
/** It is said again a little later. */
const UNSAID = 'unsaid';
/** So long may the present work take to end before others begin. */
const BEGINS = 90_000;
const words = ({ title, youCan }: { title: string; youCan?: string | undefined }) => `${title}. ${youCan ?? ''}`.trim();
const isChosen = (body: unknown): body is Chosen => {
  const { mine, others, picked } = (body ?? {}) as Partial<Chosen>;
  return [mine, others, picked].every(Array.isArray);
};
/** The others by names that mean the same to everybody. */
const named = <T extends Chosen>(chosen: T): T => ({
  ...chosen,
  others: chosen.others.map((one) => ({ ...one, name: otherName(one.name) })),
  picked: chosen.picked.map((one) => ({ ...one, name: otherName(one.name) })),
  ...(chosen.elsewhere ? { elsewhere: chosen.elsewhere.map((one) => ({ ...one, computer: otherName(one.computer) })) } : {}),
});
const listed = (names: readonly string[]) => names.map((name) => `@${name}`).join(', ');

type Wish = Omit<Extract<Command, { type: 'schedule' }>, 'type'>;

const cannot = (held: Parameters<typeof placeOf>[0] & { username: string }, drawn?: boolean) =>
  drawn && held.set == null ? say('@{username}: it is one of those that {computer} collects from now, so it cannot be collected here. Its turn comes there.', { username: held.username, computer: held.computer }) : say('@{username}: {place}, so it cannot be collected here now. {next}', { username: held.username, place: placeOf(held), next: held.set == null ? say('Choose it once that computer has collected it.') : say('To collect it on this computer, move it into a set of this computer first.') });

const unread = () => say('The interval cannot be set, as the server is not reached yet. Check the server and try again.');
const saving = () => say('The last choice is still being saved on the server. Try again in a moment.');
const changed = () => words(REFUSALS['set_changed']!);
const unsaved = (answer: ProfileAnswer) => ({
  ok: false,
  words: failedHere(answer)
    ? words(REFUSALS['engine_silent']!)
    : answer.status === 401 || answer.status === 403
      ? words(TRIALS['app_refused']!)
      : say('The choice could not be saved on the server. Check that the server is reached and try again.'),
});

export class Schedule {
  #now: Chosen | undefined;
  #busy = false;
  /** The server answers, and knows no such thing. */
  behind = false;
  #asked = 0;
  #age = 0;
  /** What the server was told last of the profiles that are collected from now. */
  #told: { ids: string; at: number } | undefined;
  /** These were picked just now, and the work before them may still have to end. */
  #picked = 0;

  constructor(
    readonly ask: AskServer,
    readonly changed: () => void,
  ) {}

  /** The server draws the profiles of every computer, and the sets rest. Nothing before it said so. */
  get draws() {
    return this.behind ? false : this.#now && this.#now.drawn === true;
  }
  /** Nothing before the server told it, or while it is from before this. */
  get view(): ScheduleView | undefined {
    return this.#now && { ...this.#now, busy: this.#busy };
  }

  /** Another server, or the same one renewed. */
  async begin(now = Date.now()) {
    this.#asked = 0;
    this.#told = undefined;
    const before = this.#now;
    await this.look(now);
    return !this.behind && this.#now !== before;
  }

  /** These cannot be had in the turn of `due`, so it does not wait for them. */
  async passes(names: readonly string[], due: string): Promise<boolean> {
    for (const name of names) {
      const mine = this.view?.mine.flatMap(({ profiles }) => profiles);
      const profile = mine?.find(({ username }) => username === name)?.id;
      if (profile === undefined) continue;
      const { status, body } = await this.ask({ method: 'POST', path: '/chosen/passed', body: { profile, due_at: due } });
      if (status !== 200 || !isChosen(body)) return false;
      this.#age++;
      this.#now = named(body);
    }
    return true;
  }

  /** The owner wants to collect from these now, instead of whatever goes on. Why not, or nothing.
   * The server decides, as the same may be picked on two computers at once. */
  asks(command: Command, profiles: readonly Profile[], stopped: (name: string) => boolean): Promise<string | undefined> | string | undefined {
    const now = this.view;
    if (!now) return undefined;
    if (command.type === 'switch-profile') {
      // What was begun here may come to its end here.
      const held = stopped(command.name) ? undefined : heldFromNow(now, command.name);
      return held && cannot(held, this.draws);
    }
    if (command.type !== 'collect-chosen' && command.type !== 'change-chosen') return undefined;
    // What is left of an earlier choice was the owner's word already, also where another computer has it too.
    const before = command.type === 'change-chosen' ? command.was : [];
    const names = command.names.filter((name) => !before.includes(name) || !heldFromNow(now, name));
    // Its own sets are its own, whoever else is at one of them.
    if (command.names.every((name) => before.includes(name) || now.mine.some((one) => one.profiles.some(({ username }) => username === name)))) return undefined;
    return this.#picks(names, profiles);
  }
  async #picks(names: readonly string[], profiles: readonly Profile[], now = Date.now()) {
    const ids = names.flatMap((name) => profiles.find(({ username }) => username === name)?.id ?? []);
    this.#age++;
    const answer = await this.ask({ method: 'PUT', path: '/chosen/now', body: { profiles: ids, begin: true } });
    if (answer.status !== 200 || !isChosen(answer.body)) return words(REFUSALS['engine_silent']!);
    const { elsewhere = [], ...rest } = named(answer.body);
    this.#age++;
    this.#now = rest;
    this.changed();
    if (elsewhere.length) return elsewhere.map((one) => cannot(one, this.draws)).join(' ');
    this.#told = { ids: String(ids), at: now };
    this.#picked = now;
    return undefined;
  }

  /** Call often. What the owner picked on this computer and is not done, for the other computers to see. */
  async says(names: readonly string[], profiles: readonly Profile[], now = Date.now()) {
    // The names say nothing before the profiles are read.
    if (this.#busy || !this.#now || (names.length && !profiles.length)) return;
    const ids = names.flatMap((name) => profiles.find(({ username }) => username === name)?.id ?? []);
    const told = this.#told;
    if (told?.ids === String(ids)) this.#picked = 0;
    else if (this.#picked && Math.abs(now - this.#picked) < BEGINS) return;
    this.#picked = 0;
    if (told?.ids === UNSAID && Math.abs(now - told.at) < EVERY) return;
    if (told?.ids === String(ids) && Math.abs(now - told.at) < (ids.length ? REMIND : Infinity)) return;
    this.#told = { ids: String(ids), at: now };
    const { status, body } = await this.ask({ method: 'PUT', path: '/chosen/now', body: { profiles: ids } });
    if (status !== 200 || !isChosen(body)) return void (this.#told = { ids: UNSAID, at: now });
    this.#age++;
    this.#now = named(body);
    this.changed();
  }

  /** Call often. It asks the server when it is time, and also after the clock was put back. */
  async look(now = Date.now()) {
    if (this.#busy || Math.abs(now - this.#asked) < EVERY) return;
    this.#asked = now;
    const age = ++this.#age;
    const { status, body } = await this.ask({ method: 'GET', path: '/chosen' });
    if (age !== this.#age) return;
    this.behind = status === 404;
    if (this.behind) this.#now = undefined;
    else if (status !== 200 || !isChosen(body)) return;
    else this.#now = named(body);
    this.changed();
  }

  changes(command: Extract<Command, { type: 'schedule' | 'schedule-left' }>, profiles: readonly Profile[]) {
    return command.type === 'schedule' ? this.choose(command, profiles) : this.left(command);
  }

  /** A set whose computer is away comes here or ends. */
  async left({ computer, set, take }: Omit<Extract<Command, { type: 'schedule-left' }>, 'type'>): Promise<{ ok: boolean; words: string }> {
    const refused = (words: string) => ({ ok: false, words });
    if (!this.#now) return refused(unread());
    if (this.#busy) return refused(saving());
    const one = this.#now.others.find((other) => other.computer === computer && other.set === set);
    if (!one) return refused(say('That computer has no such set. It may have been moved or deleted already.'));
    return this.#sends(async () => {
      const answer = await this.ask({ method: 'POST', path: '/chosen/left', body: { computer, set, take } });
      const { status, body } = answer;
      if (status === 200 && isChosen(body)) {
        this.#now = named(body);
        return { ok: true, words: take ? say('The set of {computer} is now on this computer. Its interval and what is left of it stay the same.', { computer: one.name }) : say('The set of {computer} was deleted. Its profiles can be chosen on any computer.', { computer: one.name }) };
      }
      const code = (body as { code?: unknown } | null | undefined)?.code;
      if (code === 'sets_full') return refused(say('This computer has no free set. It can have up to {sets}. Empty one set of this computer and try again.', { sets: this.#now!.sets }));
      if (code === 'computer_there') return refused(say('The app on {computer} was running until just now. Change it on that computer, or quit the app there and try again after 10 minutes.', { computer: one.name }));
      return unsaved(answer);
    });
  }
  async #sends<T>(send: () => Promise<T>): Promise<T> {
    this.#busy = true;
    this.#age++;
    this.changed();
    try {
      return await send();
    } finally {
      this.#busy = false;
      this.changed();
    }
  }

  /** What to tell the owner. `ok`: the server has it now, though perhaps not all of it. */
  async choose({ names, every, set, take, computer, was }: Wish, profiles: readonly Profile[]): Promise<{ ok: boolean; words: string }> {
    const refused = (words: string) => ({ ok: false, words });
    if (!this.#now) return refused(unread());
    if (this.#busy) return refused(saving());
    const { most } = this.#now;
    if (names.length > most) return refused(say('A set can have up to {most} profiles. You chose {chosen}.', { most, chosen: names.length }));
    const of = computer === undefined ? undefined : this.#now.others.find((one) => one.computer === computer && one.set === set);
    if (computer !== undefined && !of) return refused(changed());
    const listedOnes = [...this.#now.mine, ...this.#now.others].flatMap((one) => one.profiles);
    const id = (name: string) => [...profiles, ...listedOnes].find(({ username }) => username === name)?.id;
    const unknown = names.filter((name) => id(name) === undefined);
    if (unknown.length) return refused(say('The server has no such profile: {names}. Check the name on the Profiles screen.', { names: listed(unknown) }));
    const change: ChosenChange = { profiles: names.map((name) => id(name)!), every, ...(set === undefined ? {} : { set }), ...(take?.length ? { take: take.map((name) => id(name)!) } : {}), ...(computer === undefined ? {} : { computer }) };
    // One that nobody knows any more is another one than before.
    if (was) change.was = { profiles: was.names.map((name) => id(name) ?? 0), every: was.every };
    return this.#sends(async () => {
      const answer = await this.ask({ method: 'PUT', path: '/chosen', body: { ...change } });
      const { status, body } = answer;
      if (status === 200 && isChosen(body)) {
        const { elsewhere = [], ...now } = named(body);
        this.#now = now;
        if (elsewhere.length) return { ok: true, words: elsewhere.map((one) => say('@{username}: {place}, so it was left there.', { username: one.username, place: placeOf(one) })).join(' ') };
        if (of) return { ok: true, words: names.length ? say('Set {number} of {computer} was changed. That computer finishes the profile it is at and then continues with the change.', { computer: of.name, number: of.set }) : say('Set {number} of {computer} was deleted. That computer still finishes the profile it is at.', { computer: of.name, number: of.set }) };
        return { ok: true, words: names.length ? say('This computer collects them at the interval you set.') : now.mine.length ? say('That set is no longer collected. The other sets stay as they are.') : say('This computer collects no profiles at intervals.') };
      }
      if ((body as { code?: unknown } | null | undefined)?.code !== 'set_changed') return unsaved(answer);
      // The owner looks at it next, so it is read at once.
      this.#asked = 0;
      return refused(changed());
    });
  }
}
