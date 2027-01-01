// Carries out what the owner asks of the host, one step after the other. Stopped work never stands
// in the way: it is put aside, and goes on when chosen again.
import { isActive } from '../../host/base/run-presentation';
import type { Host, HostState } from '../../host/base/types';
import { MOST_CHOSEN, type Command, type CommandAnswer } from '../../shared/view';
import { captionSetup, changesCaptions, readsCaptions } from '../captions/captions';
import { hostCommands, problemWords } from './engine-view';
import { cutOff, whyNot } from './refusals';
import { say } from '../../shared/words/say';

export type Choose = Extract<Command, { type: 'select-profile' }> | { type: 'all-profiles' };
export const chooses = (command: Command): command is Choose =>
  command.type === 'select-profile' || command.type === 'all-profiles';
/** What sets the work going. */
export const BEGINS: readonly Command['type'][] = ['collect', 'resume', 'retry'];
/** How long stopped work may take to be put aside before the owner is told. */
const SETTLE = 60_000;
const rests = () => say('It is resting and continues by itself when the time comes. To change now, press Do not continue automatically first.');

const busyNow = () => say('It cannot be changed while collecting. Pause and then choose.');
const unprepared = () => say('It has not started, as the settings have not come from the server yet. Press again in a moment.');
const missed = () => say('It could not change to the chosen profile. Choose the profile again.');

/** Whose work begins next. Nobody's name stands for all profiles. */
const chosenIn = ({ mode, selectedProfile, recovery: { current } }: HostState) =>
  current ? (current.profile_username ?? '') : mode === 'all' ? '' : selectedProfile;
const nameOf = (command: Choose) => (command.type === 'select-profile' ? command.name : '');

/** Why stopped work cannot be put aside for now. */
const keepsWork = ({ connection }: HostState) =>
  connection.phase === 'ready'
    ? problemWords('saved_full')
    : say('The current work cannot be put aside, as the server is not reached. Try again once it is connected.');
/** It collects, and nothing is asked of the owner. */
const goesOn = (run: HostState['run']) => (run.phase === 'starting' || run.phase === 'working') && !run.situation;

export const DONE: CommandAnswer = { ok: true };
/** The request fits nothing that can be done now. The screen does not offer it then. */
export const nothing = (): CommandAnswer => ({ ok: false, code: 'nothing_to_do', message: say('There is nothing like that to do now.') });

/** The owner asked for the work just now. `sameProfile`: they were asked whose this profile is, and go on with it. */
export type OwnersWord = { asked: true; sameProfile?: string | undefined };
/** What is said with work that begins. `visit`: it takes one share of its profile, as others of the chosen wait for their turn. */
export type Beginning = Partial<OwnersWord> & { visit?: true | undefined };
function saidBy(request: { type?: string } | undefined, { asked, sameProfile, visit }: Beginning) {
  if (request?.type !== 'start' && request?.type !== 'resume' && request?.type !== 'retry') return request;
  return { ...request, ...(asked ? { asked } : {}), ...(visit ? { visit } : {}), ...(sameProfile && request.type === 'resume' ? { sameProfile } : {}) };
}

type Parts = {
  host(): Host | undefined;
  /** Another request, as if the owner had made it. */
  command(command: Command): Promise<CommandAnswer>;
  /** Says why not, on the screen and to whoever asked. */
  refuse(words: string, code?: CommandAnswer['code']): CommandAnswer;
  /** The host knows something new that it tells only a moment later. */
  read(state: HostState): void;
  trace(): Promise<void>;
  /** Whether what a new app needs before its first work is here. It waits a while, as long as `holds`. */
  prepared(holds: () => boolean): Promise<boolean>;
  /** Work is about to begin. */
  begins(): void;
  changed(): void;
};

export class Orders {
  readonly #parts: Parts;
  #switching = false;
  /** The stopped work is put aside as soon as it has ended, however long that takes. */
  #putsAside = false;
  /** Counts what the owner decided. Work that has yet to begin does so only for the last of it. */
  #decision = 0;
  /** So much is on its way to begin. */
  #beginning = 0;

  constructor(parts: Parts) {
    this.#parts = parts;
  }

  /** The work is being changed for another. */
  get switching() {
    return this.#switching;
  }
  /** Work was asked for and has yet to begin, for example until the profiles are read. */
  get beginning() {
    return this.#beginning > 0;
  }
  /** The owner decides anew about the work. */
  decided() {
    this.#decision++;
    this.#putsAside = false;
  }

  /** The owner stopped work that took long to end. */
  putAside({ controller }: Host) {
    const { state } = controller;
    if (!this.#putsAside || controller.busy || isActive(state.run)) return;
    this.#putsAside = false;
    if (state.recovery.canSave) void controller.execute({ type: 'save-current' });
  }

  /** Work of this profile was put aside here and can go on. */
  stopped(name: string) {
    const { saved = [] } = this.#parts.host()?.controller.state.recovery ?? {};
    return saved.some(({ profile_username }) => profile_username === name);
  }

  /** Whether another choice can be made now. What is refused decides nothing. */
  takes(command: Command): boolean {
    const state = this.#parts.host()?.controller.state;
    if (!state || (!chooses(command) && command.type !== 'switch-profile' && command.type !== 'collect-chosen')) return true;
    if (this.#switching) return false;
    const ends = state.run.phase === 'stopping';
    const rests = state.run.retryAt !== undefined;
    const free = ends || !(isActive(state.run) || rests);
    // Too many are refused, and what goes on is left alone.
    if (command.type === 'collect-chosen') return command.names.length <= MOST_CHOSEN && (free || command.switch === true);
    if (command.type !== 'switch-profile') return free;
    return free || state.mode !== 'one' || state.selectedProfile !== command.name;
  }

  /** From the work on one profile to another, also during a rest. The photo at hand is finished first. */
  async switchTo(name: string): Promise<CommandAnswer> {
    this.#beginning++;
    try {
      return await this.#switch(name);
    } finally {
      this.#beginning--;
    }
  }
  async #switch(name: string): Promise<CommandAnswer> {
    const controller = this.#parts.host()?.controller;
    if (!controller || this.#switching) return nothing();
    if (!this.takes({ type: 'switch-profile', name })) return nothing();
    // Without anything in the way the choice is made at once, before somebody else decides anew.
    const decision = this.#inTheWay(controller) ? await this.#frees(controller) : this.#decision;
    if (typeof decision !== 'number') return decision;
    if (decision !== this.#decision) return nothing();
    const chosen = await this.choose({ type: 'select-profile', name });
    if (decision !== this.#decision) return nothing();
    return chosen.ok ? this.#parts.command({ type: 'collect' }) : chosen;
  }

  /** The server holds the limits and the rests for the account, so another profile waits as long. */
  #inTheWay({ state: { run } }: Host['controller']) {
    return isActive(run) || run.retryAt !== undefined;
  }

  /** Ends the present work, so that others can begin. Answers which decision that was, or why not. */
  async #frees(controller: Host['controller']): Promise<CommandAnswer | number> {
    const running = () => isActive(controller.state.run);
    const stopped = this.#parts.command({ type: 'stop' });
    const decision = this.#decision;
    await stopped;
    const end = Date.now() + SETTLE;
    while ((running() || controller.busy) && Date.now() < end) await new Promise((done) => setTimeout(done, 50));
    if (running()) return this.#parts.refuse(say('It is still finishing the current photo. Choose the profile after it has stopped.'));
    // The choice puts it aside by itself.
    this.#putsAside = false;
    return decision;
  }

  /** Before several are collected from in turn: all of them are known, and nothing else goes on. */
  async makesWay({ names, switch: over }: Extract<Command, { type: 'collect-chosen' }>): Promise<CommandAnswer> {
    const controller = this.#parts.host()?.controller;
    if (!controller || this.#switching) return nothing();
    const { refuse } = this.#parts;
    if (names.length > MOST_CHOSEN) return refuse(say('You can choose up to {most} profiles at once. You chose {chosen}.', { most: MOST_CHOSEN, chosen: names.length }));
    if (!this.takes({ type: 'collect-chosen', names, ...(over ? { switch: over } : {}) })) return refuse(busyNow());
    this.#beginning++;
    try {
      const decision = this.#decision;
      const unknown = () => names.filter((name) => !controller.state.profiles.some(({ username }) => username === name));
      if (unknown().length) {
        await this.settled();
        await controller.execute({ type: 'refresh-profiles' });
        await this.settled();
      }
      const reached = await this.#reaches();
      if (decision !== this.#decision) return nothing();
      if (!reached) return refuse(cutOff(controller.state));
      if (unknown().length) return refuse(say('These profiles are not on: {names}. Check the name and the switch on the Profiles screen.', { names: unknown().join(', ') }));
      if (!this.#inTheWay(controller)) return DONE;
      const freed = await this.#frees(controller);
      if (typeof freed !== 'number') return freed;
      return freed === this.#decision ? DONE : nothing();
    } finally {
      this.#beginning--;
    }
  }

  /** Ends the present work and puts it aside. The choice of the owner stands, so it decides nothing.
   * `beginning`: also work that has yet to begin. */
  async letsGo(beginning = false): Promise<void> {
    if (beginning) {
      this.#decision++;
      await this.#changed();
    }
    await this.run({ type: 'stop' });
    const controller = this.#parts.host()?.controller;
    const end = Date.now() + SETTLE;
    while (controller && (isActive(controller.state.run) || controller.busy) && Date.now() < end) await new Promise((done) => setTimeout(done, 50));
  }

  /** Stopped work never stands in the way: it is put aside, and goes on when chosen again. */
  async choose(command: Choose): Promise<CommandAnswer> {
    const controller = this.#parts.host()?.controller;
    if (!controller || this.#switching) return nothing();
    const { refuse } = this.#parts;
    if (controller.state.run.phase === 'stopping') {
      await this.settled();
      if (this.#switching) return nothing();
    }
    const { run } = controller.state;
    // It is what goes on already.
    if (goesOn(run) && chosenIn(controller.state) === nameOf(command)) return DONE;
    if (isActive(run))
      return refuse(busyNow());
    const chosen = () => hostCommands(controller.state, command).length === 0;
    if (chosen()) return DONE;
    if (controller.state.run.retryAt !== undefined) return refuse(rests());
    this.#switching = true;
    this.#parts.changed();
    try {
      await this.settled();
      // Without the server there is no list to choose from, and it may be back since the last look.
      if (!(await this.#reaches())) return refuse(cutOff(controller.state));
      // Added elsewhere, or here a moment ago.
      const unlisted =
        command.type === 'select-profile' && !controller.state.profiles.some(({ username }) => username === command.name);
      // The work may have been settled since the last look, or the profile was added only now.
      if ((controller.state.recovery.current && !controller.state.recovery.canSave) || unlisted) {
        await controller.execute({ type: 'refresh-profiles' });
        await this.settled();
      }
      // The work that was read just now may be of this very profile.
      if (chosen()) return DONE;
      const { current, canSave } = controller.state.recovery;
      if (current && !canSave)
        return refuse(keepsWork(controller.state));
      const answer = await this.run(command);
      await this.settled();
      this.#parts.read(controller.state);
      // The next request would begin with whoever stands there.
      if (answer.ok && chosenIn(controller.state) !== nameOf(command)) return refuse(missed());
      return answer;
    } finally {
      this.#switching = false;
      this.#parts.changed();
    }
  }

  async #changed() {
    const end = Date.now() + SETTLE;
    while (this.#switching && Date.now() < end) await new Promise((done) => setTimeout(done, 50));
  }

  async settled() {
    const controller = this.#parts.host()!.controller;
    const end = Date.now() + SETTLE;
    while (controller.busy && Date.now() < end) await new Promise((done) => setTimeout(done, 50));
  }

  /** The list of the stopped work is the server's, and not what this computer remembers. Otherwise why not. */
  async knows(): Promise<CommandAnswer | undefined> {
    await this.settled();
    return (await this.#reaches()) ? undefined : this.#parts.refuse(cutOff(this.#parts.host()!.controller.state));
  }

  /** Asks a server that was away at the last look once more, as it may be back since. */
  async #reaches(): Promise<boolean> {
    const { controller } = this.#parts.host()!;
    const { phase, bootstrapSelected } = controller.state.connection;
    if (phase !== 'error' || !bootstrapSelected) return true;
    await controller.execute({ type: 'check-connection' });
    await this.settled();
    return controller.state.connection.phase === 'ready';
  }

  /** `word`: the owner's, and nothing without it that begins by itself. */
  async run(command: Command, word?: Beginning): Promise<CommandAnswer> {
    if (!BEGINS.includes(command.type)) return this.#run(command);
    const decision = this.#decision;
    this.#beginning++;
    try {
      return await this.#run(command, () => decision === this.#decision, word);
    } finally {
      this.#beginning--;
    }
  }
  /** `holds` is whether the owner still wants it. */
  async #run(command: Command, holds = () => true, word?: Beginning): Promise<CommandAnswer> {
    const controller = this.#parts.host()?.controller;
    if (controller && [...BEGINS, 'check-connection', 'enroll', 'switch-account'].includes(command.type)) {
      // Nothing cuts a rest short except the owner's cancelling it.
      if (BEGINS.includes(command.type) && controller.state.run.retryAt !== undefined) {
        return this.#parts.refuse(rests());
      }
      // Pressed twice, or asked for by the command line and the window at once.
      if (BEGINS.includes(command.type) && goesOn(controller.state.run)) return DONE;
      // It is for the profile that is just being changed to.
      if (BEGINS.includes(command.type)) await this.#changed();
      // Reading the profiles or an end of a run may still go on for a moment.
      if (!['starting', 'working'].includes(controller.state.run.phase)) await this.settled();
      if (BEGINS.includes(command.type) && !(await this.#reaches())) {
        return this.#parts.refuse(say('It cannot start, as the server is not reached. Try again once it is connected.'));
      }
    }
    if (BEGINS.includes(command.type)) {
      const prepared = await this.#parts.prepared(holds);
      // The owner may have thought better of it meanwhile, and be on the page.
      if (!holds()) return nothing();
      if (!prepared) return this.#parts.refuse(unprepared());
      this.#parts.begins();
      await this.#parts.trace();
    }
    const requests = controller ? hostCommands(controller.state, command) : [];
    if (!controller || !requests.length) return nothing();
    let answer = DONE;
    // Without the settings the first request only reads them.
    let unread = changesCaptions(command) && !['caption-refresh', 'caption-check'].includes(command.type) &&
      !readsCaptions(controller.state);
    for (const [index, entry] of requests.entries()) {
      // The second half of a choice needs the stopped work out of the way.
      if (chooses(command) || (!changesCaptions(command) && (index > 0 || typeof entry === 'function'))) await this.settled();
      if (!holds()) return nothing();
      const wanted = typeof entry === 'function' ? entry(controller.state) : entry;
      const request = word ? saidBy(wanted, word) : wanted;
      // There is nothing left to put aside.
      if (!request && command.type === 'stop') {
        this.#putsAside = controller.busy;
        if (index === 0 && !this.#putsAside) answer = controller.state.recovery.current ? this.#parts.refuse(keepsWork(controller.state)) : nothing();
        break;
      }
      const reply = request && (await controller.execute(request, command.type === 'switch-account' && command.confirmed));
      // What the look found says better why there is no first setup.
      if (!request && unread) break;
      if (reply?.ok && index > 0) unread = false;
      if (!reply?.ok) {
        // The hosts answer about captions in English, so the screen has its own sentence.
        answer = !changesCaptions(command)
          ? this.#parts.refuse(...whyNot(controller.state, reply?.code))
          : this.#parts.refuse(
              reply?.message === 'captions_setup_failed'
                ? problemWords('captions_setup_failed')
                : say('The caption computer could not be checked. Look at the address, the name of the model and whether that computer is on, and try again in a moment.'),
            );
        break;
      }
    }
    if (unread && answer.ok) {
      if (readsCaptions(controller.state)) answer = this.#parts.refuse(say('The caption settings have just been read. Try once more.'));
      else {
        const found = captionSetup(controller.state)?.state;
        const why = found && (found !== 'ready' ? problemWords(found) : say('Captions have not been started yet. Start them on the Captions screen or with {command} first.', { command: '`muselens app captions setup`' }));
        answer = this.#parts.refuse(why ?? say('The caption program is not installed on this computer yet.'), 'not_installed');
      }
    }
    // The host tells its news a moment later, and whoever asked looks at once.
    this.#parts.read(controller.state);
    this.#parts.changed();
    return answer;
  }
}
