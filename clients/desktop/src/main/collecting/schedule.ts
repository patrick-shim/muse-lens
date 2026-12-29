// The profiles that this computer collects from by itself, again and again. The server keeps
// which computer has which of them and says when their turn comes: `server/crates/core/src/collection/chosen.rs`.
import type { Chosen, ChosenChange, Profile } from '../../../../../server/generated/web-v1';
import { REFUSALS, TRIALS } from '../../../../../server/generated/situations';
import { heldFromNow, placeOf } from '../../shared/schedule-words';
import type { Command, ProfileAnswer, ScheduleView } from '../../shared/view';
import { otherName } from '../../../../../ui/src/words/computer-names';
import { failedHere } from '../server/directory';
import type { AskServer } from '../server/server-routes';

/** Another computer may have taken some of them, and the time goes on. The owner may look at both. */
const EVERY = 20_000;
/** The server forgets what is not said for days. */
const REMIND = 3_600_000;
/** It is said again a little later. */
const UNSAID = 'unsaid';
/** So long may the present work take to end before others begin. */
const BEGINS = 90_000;
const words = ({ title, youCan }: { title: string; youCan?: string | undefined }) => `${title}. ${youCan ?? ''}`.trim();
const isChosen = (body: unknown): body is Chosen => Array.isArray((body as Partial<Chosen> | undefined)?.others);
/** The others by names that mean the same to everybody. */
const named = <T extends Chosen>(chosen: T): T => ({
  ...chosen,
  others: chosen.others.map((one) => ({ ...one, name: otherName(one.name) })),
  ...(Array.isArray(chosen.picked) ? { picked: chosen.picked.map((one) => ({ ...one, name: otherName(one.name) })) } : {}),
  ...(chosen.elsewhere ? { elsewhere: chosen.elsewhere.map((one) => ({ ...one, computer: otherName(one.computer) })) } : {}),
});
const listed = (names: readonly string[]) => names.map((name) => `@${name}`).join(', ');

type Wish = Omit<Extract<Command, { type: 'schedule' }>, 'type'>;

/** The older ones know one set only, and name neither it nor how many there can be. */
const sets = ({ mine, own, sets }: Partial<Chosen>) => ({ mine: (mine ?? (own ? [own] : [])).map((one) => ({ ...one, set: one.set ?? 1 })), sets: sets ?? 1 });
const cannot = (held: Parameters<typeof placeOf>[0] & { username: string }) =>
  `@${held.username} 프로필은 ${placeOf(held)} 여기서 지금 받을 수 없습니다. ${held.set == null ? '그 컴퓨터가 다 받은 뒤에 골라 주세요.' : '이 컴퓨터에서 받으려면 먼저 이 컴퓨터의 묶음으로 옮겨 주세요.'}`;

const UNREAD = '서버가 이전 버전이거나 아직 닿지 않아 주기를 정할 수 없습니다. 서버를 확인한 뒤 다시 해 주세요.';
const SAVING = '앞서 고른 것을 서버에 저장하고 있습니다. 잠시 뒤 다시 해 주세요.';
const CHANGED = words(REFUSALS['set_changed']!);
const unsaved = (answer: ProfileAnswer) => ({
  ok: false,
  words: failedHere(answer)
    ? words(REFUSALS['engine_silent']!)
    : answer.status === 401 || answer.status === 403
      ? words(TRIALS['app_refused']!)
      : '고른 것을 서버에 저장하지 못했습니다. 서버에 닿는지 확인하고 다시 해 주세요.',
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

  /** Nothing before the server told it, or while it is from before this. */
  get view(): ScheduleView | undefined {
    return this.#now && { ...this.#now, ...sets(this.#now), busy: this.#busy };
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
      return held && cannot(held);
    }
    if ((command.type !== 'collect-chosen' && command.type !== 'change-chosen') || this.#now?.sets === undefined) return undefined;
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
    if (elsewhere.length) return elsewhere.map(cannot).join(' ');
    this.#told = { ids: String(ids), at: now };
    this.#picked = now;
    return undefined;
  }

  /** Call often. What the owner picked on this computer and is not done, for the other computers to see. */
  async says(names: readonly string[], profiles: readonly Profile[], now = Date.now()) {
    // An earlier server does not know it, and the names say nothing before the profiles are read.
    if (this.#busy || !this.#now || !Array.isArray(this.#now.picked) || (names.length && !profiles.length)) return;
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

  /** Call often. It asks the server when it is time. */
  async look(now = Date.now()) {
    if (this.#busy || now - this.#asked < EVERY) return;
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
    if (!this.#now) return refused(UNREAD);
    if (this.#busy) return refused(SAVING);
    const one = this.#now.others.find((other) => other.computer === computer && (other.set ?? 1) === set);
    if (!one) return refused('그 컴퓨터에 그 묶음이 없습니다. 이미 옮겼거나 지웠을 수 있습니다.');
    return this.#sends(async () => {
      const answer = await this.ask({ method: 'POST', path: '/chosen/left', body: { computer, set, take } });
      const { status, body } = answer;
      if (status === 200 && isChosen(body)) {
        this.#now = named(body);
        return { ok: true, words: take ? `${one.name}에 있던 묶음을 이 컴퓨터로 옮겼습니다. 주기와 남은 차례는 그대로입니다.` : `${one.name}에 있던 묶음을 지웠습니다. 그 프로필은 어느 컴퓨터에서나 고를 수 있습니다.` };
      }
      const code = (body as { code?: unknown } | null | undefined)?.code;
      if (code === 'sets_full') return refused(`이 컴퓨터에 빈 묶음이 없습니다. 묶음은 ${sets(this.#now!).sets}개까지입니다. 이 컴퓨터의 묶음 하나를 비운 뒤 다시 해 주세요.`);
      if (code === 'computer_there') return refused(`${one.name}의 앱이 방금까지 켜져 있었습니다. 그 컴퓨터에서 바꾸거나, 앱을 끄고 10분 뒤에 다시 해 주세요.`);
      if (status === 404) return refused('서버가 이전 버전이라 다른 컴퓨터의 묶음을 옮기거나 지울 수 없습니다. 서버를 새 버전으로 바꾼 뒤 다시 해 주세요.');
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
    if (!this.#now) return refused(UNREAD);
    if (this.#busy) return refused(SAVING);
    const { most, sets: several } = this.#now;
    if (several === undefined && (set ?? 1) > 1) return refused('서버가 이전 버전이라 묶음을 하나만 둘 수 있습니다. 서버를 새 버전으로 바꾼 뒤 다시 해 주세요.');
    if (names.length > most) return refused(`한 묶음에 ${most}개까지 정할 수 있습니다. ${names.length}개를 고르셨습니다.`);
    const of = computer === undefined ? undefined : this.#now.others.find((one) => one.computer === computer && one.set === set);
    if (computer !== undefined && !this.#now.anywhere) return refused('서버가 이전 버전이라 다른 컴퓨터의 묶음을 바꿀 수 없습니다. 서버를 새 버전으로 바꾼 뒤 다시 해 주세요.');
    if (computer !== undefined && !of) return refused(CHANGED);
    const listedOnes = [...sets(this.#now).mine, ...this.#now.others].flatMap((one) => one.profiles);
    const id = (name: string) => [...profiles, ...listedOnes].find(({ username }) => username === name)?.id;
    const unknown = names.filter((name) => id(name) === undefined);
    if (unknown.length) return refused(`서버에 없는 프로필입니다: ${listed(unknown)}. 프로필 화면에서 이름을 확인해 주세요.`);
    const change: ChosenChange = { profiles: names.map((name) => id(name)!), every, ...(several === undefined || set === undefined ? {} : { set }), ...(take?.length ? { take: take.map((name) => id(name)!) } : {}), ...(computer === undefined ? {} : { computer }) };
    // One that nobody knows any more is another one than before.
    if (was && this.#now.anywhere) change.was = { profiles: was.names.map((name) => id(name) ?? 0), every: was.every };
    return this.#sends(async () => {
      const answer = await this.ask({ method: 'PUT', path: '/chosen', body: { ...change } });
      const { status, body } = answer;
      if (status === 200 && isChosen(body)) {
        const { elsewhere = [], ...now } = named(body);
        this.#now = now;
        if (elsewhere.length) return { ok: true, words: elsewhere.map((one) => `@${one.username} 프로필은 ${several === undefined ? `${one.computer}에서 맡고 있어` : placeOf(one)} 그대로 두었습니다.`).join(' ') };
        if (of) return { ok: true, words: names.length ? `${of.name}의 묶음 ${of.set}: 바꿨습니다. 그 컴퓨터는 받는 중인 프로필까지만 마저 받고, 바뀐 대로 이어 갑니다.` : `${of.name}의 묶음 ${of.set}: 지웠습니다. 그 컴퓨터가 받는 중인 프로필은 마저 받습니다.` };
        return { ok: true, words: names.length ? '이 컴퓨터가 정한 주기마다 받습니다.' : sets(now).mine.length ? '그 묶음은 이제 받지 않습니다. 다른 묶음은 그대로입니다.' : '이 컴퓨터가 주기마다 받는 프로필이 없습니다.' };
      }
      if ((body as { code?: unknown } | null | undefined)?.code !== 'set_changed') return unsaved(answer);
      // The owner looks at it next, so it is read at once.
      this.#asked = 0;
      return refused(CHANGED);
    });
  }
}
