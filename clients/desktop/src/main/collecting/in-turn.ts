// "All profiles" also means those whose work was stopped. The server gives such a profile no second
// work and goes past it, so the app goes on with each of them first, one after the other, and then
// collects from all the others. Several profiles that the owner chose go the same way, and nobody
// comes after them. While more than one of them is to come, each run is a visit: the server gives it
// one share of the posts of its profile. A profile of which a visit left posts goes to the end of
// those that are to come, so that every one of them is seen again before any is finished.
import { isActive } from '../../host/base/run-presentation';
import type { HostState } from '../../host/base/types';
import type { Situation } from '../../../../../ui/src/words/words';
import type { AppView, Command, CommandAnswer, Missed } from '../../shared/view';
import type { Own } from '../base/own';
import { BEGINS, DONE, nothing, type Beginning, type Choose, type OwnersWord } from './orders';

/** What is wrong with one profile only, or may be. The others go on. */
const PASSED: readonly (Situation | undefined)[] = ['profile_private', 'profile_gone', 'profile_replaced', 'profile_off', 'posts_unread', 'list_unread', 'server_unread', 'server_disagrees'];
/** Why a chosen profile cannot be had now, though its work would wait for it. The others do not. */
const TAKEN: { readonly [reason: string]: Situation } = { browser_busy: 'other_computer', claim_profile_unavailable: 'profile_off' };
/** With these the owner wants something else than all of them. */
const ENDS: readonly Command['type'][] = ['stop', 'select-profile', 'switch-profile', 'all-profiles', 'collect-chosen'];
/** Such work goes on, or begins again. The server keeps the other, and the owner is told of it. */
const GOES: readonly string[] = ['resumable', 'retryable_failed'];
const HOLDS: readonly Command['type'][] = ['pause', 'cancel-wait'];

type Parts = {
  own: Own;
  state(): HostState | undefined;
  /** The list of the stopped work was read from the server. Otherwise the answer why not. */
  knows(): Promise<CommandAnswer | undefined>;
  choose(command: Choose): Promise<CommandAnswer>;
  run(command: Command, word?: Beginning): Promise<CommandAnswer>;
  /** Ends the present work, and puts it aside. `beginning`: also what has yet to begin. */
  letsGo(beginning?: boolean): Promise<void>;
  changed(): void;
  /** So many photos the present collection has saved, with its runs before a pause. */
  saved(): number;
};

export class InTurn {
  readonly #parts: Parts;
  /** One ended, and the next has yet to begin. */
  #between = false;
  /** The owner paused. A run that ends all the same is not followed by another. */
  #held = false;
  #tried = new Set<string>();
  /** The run whose end was seen. */
  #ended: string | null = null;
  /** Counts what the owner decided. */
  #decision = 0;
  /** The run that was begun here last is to collect all of its profile, and no share of it. */
  #whole = false;
  /** When the run began that was begun from here. Another one took its work up again. */
  #begun: string | null = null;
  /** How many posts the last visit of each left in this turn. */
  #leftBefore = new Map<string, number>();
  /** Who went to the end of the chosen last: so many posts its visit collected, and so many it left. */
  #later: { name: string; posts: number; left: number } | undefined;

  constructor(parts: Parts) {
    this.#parts = parts;
  }

  get on() {
    return this.#parts.own.state.everybody === true || this.comes.length > 0;
  }
  /** Those of the chosen that are not done. The first of them has its turn. */
  get comes(): readonly string[] {
    return this.#parts.own.state.chosen?.left ?? [];
  }
  /** All of the chosen had their turn, and the owner wanted nothing else since. */
  get over() {
    return this.#parts.own.state.chosen?.left.length === 0;
  }
  /** Of the chosen that are to come only these are still wanted. The present one is finished. */
  keeps(names: readonly string[]) {
    const { chosen } = this.#parts.own.state;
    if (!chosen) return;
    const left = chosen.left.filter((name, at) => at === 0 || names.includes(name));
    if (left.length < chosen.left.length) this.#parts.own.change({ chosen: { ...chosen, left } });
  }
  /** The owner changes what is still to come. What the present one has saved stays, also when it is taken out. */
  async change({ names, was }: Omit<Extract<Command, { type: 'change-chosen' }>, 'type'>): Promise<CommandAnswer> {
    const unknown = this.comes.length ? await this.#parts.knows() : nothing();
    if (unknown) return unknown;
    const { own, state, letsGo, changed } = this.#parts;
    const { chosen } = own.state;
    const now = state();
    if (!chosen?.left.length || !now) return nothing();
    const { left } = chosen;
    const [first] = left;
    const present = now.mode === 'one' && now.selectedProfile === first;
    const waits = isActive(now.run) || now.run.retryAt !== undefined;
    const goes = this.#between ? !this.#held : present && waits;
    const begun = this.#between || (present && (waits || now.recovery.current !== null));
    // Some had their turn since the owner began to change them, and others may have come to them.
    const wanted = [...names.filter((name) => left.includes(name) || !was.includes(name)), ...left.filter((name) => !was.includes(name) && !names.includes(name))];
    const stays = wanted.includes(first!);
    const next = begun && stays ? [first!, ...wanted.filter((name) => name !== first)] : wanted;
    // They are the owner's now, whatever set they came from.
    if (next.length) own.change({ chosen: { names: [...chosen.names.filter((name) => !left.includes(name) && !next.includes(name)), ...next], left: next }, turn: undefined });
    this.#again(next);
    if (next.length && (stays || !begun)) {
      changed();
      return DONE;
    }
    const decision = ++this.#decision;
    if (next.length) this.#between = true;
    else {
      this.#forget();
      this.#off();
    }
    const before = this.#parts.saved();
    await letsGo(true);
    if (decision !== this.#decision) return DONE;
    const { run } = state() ?? now;
    if (next.length && run.startedAt !== this.#ended) this.#saves(Math.max(before, this.#parts.saved()));
    this.#ended = run.startedAt;
    if (next.length && goes && !this.#held) return this.#next();
    this.#between = false;
    changed();
    return DONE;
  }
  /** These have their turn once more, so nothing is said of the last one. */
  #again(names: readonly string[]) {
    const missed = this.missed.filter(({ name }) => !names.includes(name));
    if (missed.length < this.missed.length) this.#parts.own.change({ missed: missed.length ? missed : undefined });
  }
  #done() {
    const { chosen } = this.#parts.own.state;
    if (chosen) this.#parts.own.change({ chosen: { ...chosen, left: chosen.left.slice(1) } });
  }
  /** The present one has its next turn after all the others, with the posts that its visit left. */
  #comesAgain(posts: number, left: number) {
    const { chosen } = this.#parts.own.state;
    const [name, ...others] = chosen?.left ?? [];
    if (!chosen || !name) return;
    this.#parts.own.change({ chosen: { ...chosen, left: [...others, name] } });
    if (!left) return;
    this.#leftBefore.set(name, left);
    this.#later = { name, posts, left };
  }
  /** Photos of the profiles before the present one. The app may be closed before the end. */
  get saved() {
    return this.#parts.own.state.saved ?? 0;
  }
  #saves(more: number) {
    if (more > 0) this.#parts.own.change({ saved: this.saved + more });
  }
  /** The profiles that could not be collected from. The app may be closed before the end. */
  get missed(): readonly Missed[] {
    return this.#parts.own.state.missed ?? [];
  }
  #miss(more: readonly Missed[], but?: string) {
    const all = new Map([...this.missed.filter(({ name }) => name !== but), ...more].map((one) => [one.name, one]));
    this.#parts.own.change({ missed: all.size ? [...all.values()] : undefined });
  }
  /** For whoever looks, one collection does not end between two profiles. */
  get between() {
    return this.#between && !this.#held;
  }

  /** What the owner asked for and can have now. Gives the answer where nothing else is to be done. */
  decided(command: Command): CommandAnswer | undefined {
    if (ENDS.includes(command.type)) {
      this.#decision++;
      this.#forget();
      this.#off();
    }
    if (BEGINS.includes(command.type)) {
      this.#held = false;
      if (this.#parts.own.state.chosen && !this.on) this.#forget();
      // A new collection. One that was paused goes on with what it has.
      else if (!this.on && !this.#parts.state()?.recovery.current) this.#parts.own.change({ saved: undefined });
    }
    if (!HOLDS.includes(command.type) || !this.on) return undefined;
    this.#held = true;
    const { run } = this.#parts.state() ?? {};
    // A run is there to be stopped, or was already paused.
    if (!run || isActive(run) || !(this.#between || this.#passes(run))) return undefined;
    // The end of the last run may not have been told yet.
    if (!this.#between) this.#turn(run);
    return DONE;
  }

  #forget() {
    this.#later = undefined;
    this.#leftBefore.clear();
    this.#parts.own.change({ saved: undefined, missed: undefined, chosen: undefined });
  }
  #off() {
    this.#between = this.#held = false;
    this.#parts.own.change({ everybody: undefined, chosen: undefined });
  }

  /** How many profiles with stopped work come before all the others, without the present one. */
  get left() {
    const state = this.#parts.state();
    return this.#parts.own.state.everybody && state ? this.#stopped(state).length : undefined;
  }

  /** The profiles with stopped work that were not tried yet. */
  #stopped({ recovery, profiles }: HostState, goesOn: (disposition: string) => boolean = (one) => GOES.includes(one)) {
    return recovery.saved
      .filter(({ disposition }) => goesOn(disposition))
      .map(({ profile_username }) => profile_username ?? '')
      // The list of the profiles may not have been read yet.
      .filter((name) => name && !this.#tried.has(name) && (!profiles.length || profiles.some(({ username }) => username === name)));
  }

  /** What the owner sees of it: several profiles in turn are one collection. */
  tells(view: AppView) {
    const { left, between, saved, missed } = this;
    const { chosen } = this.#parts.own.state;
    const { run, engine } = view;
    if (left !== undefined) engine.inTurn = left;
    if (chosen && !chosen.visit) {
      const all = chosen.names.length;
      engine.chosen = { at: (chosen.left[0] === undefined ? all : chosen.names.indexOf(chosen.left[0]) + 1) || Math.min(all, all - chosen.left.length + 1), all, over: !chosen.left.length, names: chosen.names, left: chosen.left, missed: missed.map(({ name }) => name) };
      // Once its turn has come again, its run says how far it is.
      const later = this.#later;
      if (later && chosen.left.indexOf(later.name) > 0) engine.chosen.later = later;
    }
    if (between) {
      const { situation: _, ...rest } = run;
      view.run = { ...rest, state: 'working', step: 'prepare' };
    } else if (engine.chosen?.over && !['working', 'waiting'].includes(run.state)) {
      // Whatever held up the last one is told with the others that were missed.
      const { situation: _, ...rest } = run;
      view.run = { ...rest, state: 'done' };
    }
    if ((engine.selected === '' || engine.chosen?.over) && view.run.state === 'done') {
      view.saved += saved;
      if (missed.length) engine.missed = [...missed];
    }
  }

  /** Collects from these, one after the other. Nothing else goes on now. `visit`: one share of each, and whoever asked says what comes then. */
  these(names: readonly string[], word?: OwnersWord, visit?: true): Promise<CommandAnswer> {
    this.#held = false;
    this.#forget();
    this.#parts.own.change({ everybody: undefined, chosen: { names: [...names], left: [...names], ...(visit ? { visit } : {}) } });
    this.#ended = this.#parts.state()?.run.startedAt ?? null;
    return this.#next(word);
  }

  /** Nothing: all of them are one collection, as no work was stopped, or it is not about all. */
  begin(word?: OwnersWord): Promise<CommandAnswer> | undefined {
    if (this.#between) return Promise.resolve(DONE);
    const state = this.#parts.state();
    if (this.comes.length) {
      if (!state || state.recovery.current || state.run.retryAt !== undefined || isActive(state.run)) return undefined;
      this.#ended = state.run.startedAt;
      return this.#next(word);
    }
    // One profile is wanted by itself, for example after the app was closed between two of them.
    if (this.on && !state?.recovery.current) this.#off();
    if (!state || state.mode !== 'all' || state.recovery.current || state.run.retryAt !== undefined || isActive(state.run)) return undefined;
    // Work over all that was stopped is the present work of all.
    if (state.recovery.saved.some(({ profile_username, disposition }) => profile_username === null && disposition !== 'cancelled')) return undefined;
    this.#tried.clear();
    this.#forget();
    // Right after the start this computer only remembers them, and the server has yet to say how each stands.
    if (!this.#stopped(state, (one) => one !== 'cancelled').length) return undefined;
    this.#parts.own.change({ everybody: true });
    this.#ended = state.run.startedAt;
    return this.#next(word);
  }

  /** Whether the next profile's turn comes after this end. What concerns all of them stops them all. */
  #passes({ phase, situation, startedAt }: HostState['run']) {
    return !!startedAt && startedAt !== this.#ended && (phase === 'completed' || (phase === 'needs_attention' && PASSED.includes(situation)));
  }

  follow({ run, mode }: HostState) {
    // The run over all the others may have such a profile again, and says anew when it goes past it.
    if (!this.on && mode === 'all') this.#miss(run.passed ?? [], run.progress?.profile ?? undefined);
    if (this.on && !this.#between && this.#passes(run)) this.#turn(run);
    const taken = this.comes.length && !this.#between && isActive(run) && TAKEN[run.claimWait ?? ''];
    if (taken) void this.#leaves(taken);
  }
  /** Another computer has this one, so the next has its turn. */
  async #leaves(situation: Situation) {
    const decision = this.#decision;
    const [name] = this.comes;
    this.#between = true;
    await this.#parts.letsGo();
    if (decision !== this.#decision) return;
    this.#ended = this.#parts.state()?.run.startedAt ?? null;
    this.#miss([{ name: name!, situation }]);
    this.#done();
    if (this.comes.length && !this.#held) return void this.#next();
    this.#between = false;
    this.#parts.changed();
  }
  #turn(run: HostState['run']) {
    this.#ended = run.startedAt;
    // Only a visit that ended well leaves posts. What a whole collection says it left, nobody comes back for.
    const took = run.progress?.posts_processed ?? 0;
    const left = run.phase === 'completed' && this.comes.length && !this.#whole ? (run.progress?.posts_left ?? 0) : 0;
    // A visit that was sealed before the app closed or paused only waits for its end, and its run cannot say
    // what it left. So the profile comes once more, and then its run says it.
    const unsaid = run.phase === 'completed' && this.#begun !== run.startedAt && this.comes.length > 1 && !took && !run.progress?.posts_left;
    // Of pages that only fail as many are left as before. The profile does not come again for them
    // in this turn, or they would be opened at every round.
    const again = !this.#parts.own.state.chosen?.visit && (unsaid || (left > 0 && left < (this.#leftBefore.get(this.comes[0] ?? '') ?? Infinity)));
    const last = this.comes.length === 1 && !again;
    this.#between = !last;
    // The photos of the present run are counted with it.
    if (!last) this.#saves(this.#parts.saved());
    const name = run.progress?.profile ?? this.#parts.state()?.selectedProfile;
    if (run.phase === 'needs_attention' && run.situation && name) this.#miss([{ name, situation: run.situation }]);
    if (again) this.#comesAgain(took, left);
    else this.#done();
    if (last) return this.#parts.changed();
    const decision = this.#decision;
    // The host still tells of the end.
    setTimeout(() => decision === this.#decision && void this.#next(), 0);
  }

  /** `word`: only for the first of them, as nobody asks again before each. */
  async #next(word?: OwnersWord): Promise<CommandAnswer> {
    const { choose, run, knows, state, own, changed } = this.#parts;
    const decision = this.#decision;
    /** The owner wants something else, or nothing for now. */
    const over = () => decision !== this.#decision || this.#held;
    this.#between = true;
    let name: string | undefined;
    let answer = DONE;
    let taken = false;
    const { chosen } = this.#parts.own.state;
    while (!taken && answer.ok && !over()) {
      answer = (await knows()) ?? DONE;
      if (!answer.ok || over()) break;
      const now = state()!;
      [name] = chosen ? this.comes : this.#stopped(now);
      // The last of them could not be had either.
      if (chosen && !name) break;
      if (chosen && !now.profiles.some(({ username }) => username === name)) {
        this.#miss([{ name: name!, situation: 'profile_off' }]);
        this.#done();
        continue;
      }
      if (name) this.#tried.add(name);
      // The server goes past them for as long as their work is open.
      else this.#miss(this.#stopped(now, (one) => one !== 'cancelled' && !GOES.includes(one)).map((one) => ({ name: one, situation: 'problem' })));
      answer = await choose(name ? { type: 'select-profile', name } : { type: 'all-profiles' });
      if (!answer.ok || over()) break;
      // Its work may not have come back. Collecting would then be from another one.
      const { mode, selectedProfile } = state()!;
      taken = name ? mode === 'one' && selectedProfile === name : mode === 'all';
      if (taken) {
        // The last of the chosen, one alone and all profiles are collected whole.
        const visit = chosen !== undefined && (chosen.visit === true || this.comes.length > 1);
        this.#whole = !visit;
        answer = await run({ type: 'collect' }, visit ? { ...word, visit } : word);
        this.#begun = state()?.run.startedAt ?? null;
      }
      else if (name) {
        this.#miss([{ name, situation: 'problem' }]);
        if (chosen) this.#done();
      }
      else answer = nothing();
    }
    if (decision !== this.#decision) return answer;
    if (chosen) {
      // Those that are left stay chosen, whatever held them up, until the owner wants something else.
      this.#between = false;
      changed();
      return answer;
    }
    if (this.#held && !isActive(state()!.run)) {
      // All of them are chosen again, so collecting goes on with those that are left.
      this.#off();
      await choose({ type: 'all-profiles' });
      return DONE;
    }
    this.#between = false;
    if (!answer.ok) this.#off();
    else if (!name) own.change({ everybody: undefined });
    changed();
    return answer;
  }
}
