import { hostname } from 'node:os';
import type { Host, HostState, Live } from '../host/types';
import { compare } from '../shared/line';
import type { AppView, CaptionsView, Command, CommandAnswer, Judgement, ProfileRequest } from '../shared/view';
import { choiceNote } from '../shared/presentation';
import { TRIALS } from '../../../../server/generated/situations';
import type { Beside } from './captions';
import { captionRepair, captionSetup, captionsView, changesCaptions, LONGEST, readsCaptions } from './captions';
import { Collections } from './collections';
import { Directory, type Ask } from './directory';
import { SOON, hostCommands, problemWords, viewFromState } from './engine-view';
import type { Judged } from './judged';
import { Library } from './library';
import { Own } from './own';
import { awayOf, Outage } from './outage';
import { PhotoFeed } from './photos';
import { photoOf, type PhotoTrial } from './photo-trial';
import type { Pictures } from './pictures';
import { SIGN_IN, SignIn } from './sign-in';
import type { Updater } from './updater';

type Choose = Extract<Command, { type: 'select-profile' }> | { type: 'all-profiles' };
const chooses = (command: Command): command is Choose =>
  command.type === 'select-profile' || command.type === 'all-profiles';
/** A first suggestion for the name on the server, in the letters it takes. */
const COMPUTER = hostname()
  .replace(/\.local$/, '')
  .replace(/[^A-Za-z0-9._ -]+/g, '-')
  .replace(/^[^A-Za-z0-9]+/, '')
  .slice(0, 64);
/** How long stopped work may take to be put aside before the owner is told. */
const SETTLE = 60_000;
const RESTS = '쉬는 중입니다. 시간이 되면 저절로 이어서 합니다. 지금 바꾸려면 자동으로 이어서 하기를 먼저 취소해 주세요.';
/** How often the program that writes captions is looked at. It only reads small files. */
const LOOK = 1_000;
/** After this many calls without an answer the program is called less often, but never given up. */
const CALLS = 20;
const SELDOM = 300;
/** Caption computers that went away are looked for again after so many looks. */
const AWAY = 60;
/** Photos sent last may still be on their way through the server. */
const THROUGH = 120_000;

/** A server that did not answer is asked again by itself, less and less often. */
const RECHECK = 15_000;
const RECHECK_MOST = 5 * 60_000;
/** With these the owner decides about the work, so nothing planned before holds any more. */
const DECIDES: readonly Command['type'][] = ['collect', 'pause', 'resume', 'retry', 'stop', 'cancel-wait', 'select-profile', 'all-profiles', 'switch-account', 'enroll'];

/** What the backend works with beside the host. All of it can be left out. */
export type Parts = {
  updater?: Updater | undefined;
  /** Asks the server about profiles, and about the whole library. */
  ask?: Ask;
  askLibrary?: Ask;
  pictures?: Pictures;
  judged?: Judged;
  trial?: PhotoTrial;
  own?: Own;
  collections?: Collections;
};

/** The server tells its version to anyone who can reach it, so nothing secret is sent. */
async function askVersion(server: string): Promise<string | undefined> {
  const reply = await fetch(new URL('/healthz', server), { redirect: 'error', signal: AbortSignal.timeout(5000) });
  const { version } = (await reply.json()) as { version?: unknown };
  return typeof version === 'string' && /^\d{1,4}(\.\d{1,4}){2}$/.test(version) ? version : undefined;
}

const DONE: CommandAnswer = { ok: true };
/** The request fits nothing that can be done now. The screen does not offer it then. */
const NOTHING: CommandAnswer = { ok: false, code: 'nothing_to_do', message: '지금은 그렇게 할 일이 없습니다.' };

const RUNNING: readonly string[] = ['starting', 'working', 'stopping'];

export class EngineBackend {
  #listeners = new Set<(view: AppView) => void>();
  #state: HostState | undefined;
  #said: string | undefined;
  /** Changes of the caption computers run one after another. */
  #captions: Promise<unknown> = Promise.resolve();
  #waiting = 0;
  /** The list as it was before the changes now running, shown until they are done. */
  #held: CaptionsView | undefined;
  host: Host | undefined;
  readonly #photos = new PhotoFeed();
  #started: string | null = null;
  #switching = false;
  #phase = '';
  #serverVersion: string | undefined;

  readonly #updater: Updater | undefined;
  readonly #pictures: Pictures | undefined;
  /** Whose photos were shown last. */
  #whose: string | undefined;
  readonly #signIn = new SignIn();

  readonly #directory: Directory;
  /** The owner changed a profile, and the host does not know yet. */
  #listStale = false;
  #renewal: ReturnType<typeof setTimeout> | undefined;
  #running = false;

  readonly #library: Library;
  readonly #judged: Judged | undefined;
  readonly #trial: PhotoTrial | undefined;
  readonly #own: Own;
  readonly #collections: Collections;
  /** The collection on the screen, by its name on the server, and since when its time is counted. */
  #collection = '';
  /** Whose collection runs or ran last, or nobody's when it was all profiles. */
  #of: string | null = null;
  #counting: number | undefined;
  #sentAt = 0;
  readonly #looking: ReturnType<typeof setInterval>;
  #looked = '';
  #calls = 0;
  #away = 0;
  /** Whether the page of this run was opened yet. */
  #page: 'before' | 'loading' | 'open' = 'before';
  #signedIn: boolean | undefined;
  /** The work that was going on when the app was last closed is taken up once. */
  #takesUp: boolean;
  readonly #outage = new Outage();
  #goesOn = false;
  /** The stopped work is put aside as soon as it has ended, however long that takes. */
  #putsAside = false;
  /** When the server is asked again, and how often it was asked in vain. */
  #recheck = { at: 0, tries: 0 };

  constructor({ updater, ask = async () => ({ status: 0 }), askLibrary = async () => ({ status: 0 }), pictures, judged, trial, own = new Own(), collections = new Collections() }: Parts = {}) {
    this.#updater = updater;
    this.#pictures = pictures;
    this.#judged = judged;
    this.#trial = trial;
    if (trial) trial.changed = () => this.#emit();
    this.#own = own;
    this.#collections = collections;
    this.#takesUp = own.settings.autoResume && own.settings.working;
    this.#library = new Library(askLibrary, () => this.#emit(), () => this.#lookAgain());
    this.#looking = setInterval(() => this.#look(), LOOK);
    this.#looking.unref();
    this.#directory = new Directory(ask, (byOwner) => {
      if (byOwner) {
        this.#listStale = true;
        this.#renewList();
      }
      this.#emit();
    });
  }

  /**
   * The host keeps its own list of what can be collected. It is read again once nothing
   * runs or waits, as reading it must not touch a wait. Several changes in a row ask once.
   */
  #renewList() {
    clearTimeout(this.#renewal);
    if (!this.#listStale || !this.#quiet()) return;
    this.#renewal = setTimeout(() => {
      if (!this.#quiet()) return;
      this.#listStale = false;
      void this.host!.controller.execute({ type: 'refresh-profiles' }).then((reply) => {
        // Refused for now, for example while a window of the host is open.
        if (!reply.ok) this.#listStale = true;
      });
    }, 1_000);
  }

  #quiet() {
    const state = this.host?.controller.state;
    return (
      state !== undefined &&
      !state.run.retryAt &&
      !['checking', 'enrolling'].includes(state.connection.phase) &&
      !RUNNING.includes(state.run.phase)
    );
  }

  profiles(request: ProfileRequest) {
    return this.#directory.request(request);
  }

  publish = (state: HostState) => {
    this.#state = state;
    this.#follow(state);
    if (state.run.phase === 'working' && state.run.progress) this.#photos.posts(state.run.progress.posts_processed);
    const whose = state.run.progress?.profile ?? (state.mode === 'one' ? state.selectedProfile : '');
    if (whose !== this.#whose) {
      this.#whose = whose;
      this.#photos.show(this.#pictures?.latest(whose) ?? []);
    }
    const { phase, server } = state.connection;
    // Each time the connection is found good, as the server may have been renewed meanwhile.
    if (phase === 'ready' && this.#phase !== 'ready') {
      void this.#directory.read();
      void this.#library.begin();
      askVersion(server)
        .catch(() => undefined)
        .then((version) => {
          this.#serverVersion = version;
          this.#emit();
        });
    }
    this.#phase = phase;
    this.#takeUp(state);
    // A run that ended has changed the counts and the last checks.
    const running = RUNNING.includes(state.run.phase);
    if (this.#running && !running) void this.#directory.read();
    this.#running = running;
    if (this.#listStale) this.#renewList();
    if (phase === 'ready') this.#updater?.connected();
    this.#updater?.consider();
    this.#emit();
    // A wait at the start is told a little later, and nothing else may happen until then.
    if (state.run.claimWait) setTimeout(this.#emit.bind(this), SOON).unref();
  };

  /**
   * Which collection this is. One that goes on after a pause or a rest keeps its numbers,
   * also when the app was closed meanwhile.
   */
  #follow({ run, recovery, browser, mode, selectedProfile, processing }: HostState) {
    const running = RUNNING.includes(run.phase);
    if (running) this.#of = mode === 'one' ? selectedProfile : null;
    const name = recovery.current?.campaign_id;
    const begins = run.startedAt !== this.#started;
    this.#started = run.startedAt;
    const show = (next: string) => {
      this.#collection = next;
      this.#photos.begin(next ? this.#collections.of(next) : undefined);
    };
    if (begins) this.#page = 'before';
    if (this.#page === 'before' && running && browser.loading) this.#page = 'loading';
    else if (this.#page === 'loading' && !browser.loading) this.#page = 'open';
    if (begins && run.startedAt) {
      this.#count(false);
      show(name ?? `new:${run.startedAt}`);
    } else if (name && name !== this.#collection) {
      // The host often learns the name only after the run has paused.
      const same = !!recovery.current && [null, this.#of].includes(recovery.current.profile_username);
      if (this.#collection.startsWith('new:') && (running || this.#running || (same && run.phase !== 'completed'))) {
        this.#collections.rename(this.#collection, name);
        this.#collection = name;
      } else show(name);
    } else if (!name && !run.progress && !running && this.#collection) show('');
    if (running && processing && this.#collection) {
      const collection = this.#collections.of(this.#collection);
      const choice = processing.uncertain_threshold === null ? 'person' : 'any_trace';
      if (collection.choice !== choice) {
        collection.choice = choice;
        this.#collections.touched(this.#collection);
      }
    }
    if (running !== (this.#counting !== undefined)) this.#count(running);
    // Only when it begins: a pause takes this back, and the run still has some steps to end.
    if (running && !this.#running) this.#own.change({ working: true });
    // Closing the app also stops the work, but not for good.
    else if (['completed', 'failed', 'needs_attention'].includes(run.phase)) {
      const away = this.#running && awayOf(run);
      if (away) this.#outage.begins(away, run.progress?.posts_processed ?? 0);
      if (!this.#outage.away) this.#own.change({ working: false });
    }
  }

  /** The working time goes into the collection, so a crash loses little of it. */
  #count(on: boolean) {
    const now = Date.now();
    if (this.#counting !== undefined && this.#collection) {
      this.#collections.of(this.#collection).elapsed += now - this.#counting;
      if (!on) this.#photos.end(now);
      this.#collections.touched(this.#collection, !on);
    }
    this.#counting = on ? now : undefined;
  }

  /** Goes on with the work of before, once the server is there and the host knows the work. */
  #takeUp(state: HostState) {
    if (RUNNING.includes(state.run.phase) || state.run.retryAt) {
      this.#takesUp = false;
      this.#outage.ends();
    }
    if (!(this.#takesUp || this.#outage.away) || this.#goesOn || !this.host) return;
    if (state.connection.phase !== 'ready' || this.host.controller.busy) return;
    if (this.#outage.away && !this.#outage.due()) return;
    if (state.recovery.current?.disposition === 'resumable') {
      this.#takesUp = false;
      this.#goesOn = true;
      // Until it works again it still waits, and nobody is told otherwise.
      void this.#goOn().then((ok) => {
        this.#goesOn = false;
        if (ok || !this.#outage.away) return;
        this.#outage.ends();
        this.#own.change({ working: false });
        this.#emit();
      });
    } else if (this.#outage.away) {
      // The server ended the work meanwhile, so nothing is left to wait for.
      this.#outage.ends();
      this.#own.change({ working: false });
      this.#emit();
    }
  }

  /** Whether the work goes on, or waits on because there is still no way to Instagram. */
  async #goOn() {
    if (this.#outage.away === 'network_away') {
      const online = await this.host!.controller.online();
      if (!online) this.#outage.looksAgain();
      // The owner may have decided otherwise meanwhile.
      if (!online || !this.#outage.away) return true;
    }
    return (await this.#run({ type: 'resume' })).ok;
  }

  /** Asks a server again that was away, for example because this computer had no network yet. */
  #reconnect(state: HostState, now = Date.now()) {
    const { phase, bootstrapSelected } = state.connection;
    if (phase === 'ready' || !bootstrapSelected) this.#recheck = { at: 0, tries: 0 };
    if (phase !== 'error' || !bootstrapSelected) return;
    if (!this.#recheck.at) this.#recheck.at = now + RECHECK;
    if (now < this.#recheck.at || this.#switching || this.#waiting || !this.#quiet() || this.host!.controller.busy) return;
    const tries = this.#recheck.tries + 1;
    this.#recheck = { at: now + Math.min(RECHECK * 2 ** tries, RECHECK_MOST), tries };
    void this.host!.controller.execute({ type: 'check-connection' });
  }

  /** The owner stopped work that took long to end. */
  #putAside(state: HostState) {
    const controller = this.host!.controller;
    if (!this.#putsAside || controller.busy || RUNNING.includes(state.run.phase)) return;
    this.#putsAside = false;
    if (state.recovery.canSave) void controller.execute({ type: 'save-current' });
  }

  /** What the program that writes captions tells, and what the server counts. */
  #look() {
    const { host } = this;
    if (!host) return;
    const { state } = host.controller;
    this.#putAside(state);
    this.#takeUp(state);
    this.#reconnect(state);
    if (this.#phase === 'ready') void this.#library.look();
    const { captions } = host;
    if (!captions) return;
    const report = captions.report();
    const changed = this.#photos.captions(report);
    const waiting = this.#photos.waiting;
    if (changed) {
      this.#collections.touched(this.#collection);
      this.#calls = 0;
      if (this.#phase === 'ready') void this.#library.look(true);
    }
    if (waiting > 0 && !this.#running && this.#library.counts?.waiting === 0 && Date.now() - this.#sentAt > THROUGH && this.#photos.settled())
      this.#collections.touched(this.#collection);
    // It looks for photos by itself only now and then.
    const writing = !!report?.now && Date.now() - report.now.since < LONGEST;
    if (writing) this.#calls = this.#away = 0;
    else if (report && (waiting > 0 || (this.#library.counts?.waiting ?? 0) > (report.given_up_total ?? 0))) {
      if (!report.away) this.#away = 0;
      else if (this.#away++ % AWAY === 0) host.controller.captions.refresh();
      const every = this.#calls < CALLS * 10 ? 10 : report.away ? AWAY : SELDOM;
      if (this.#calls++ % every === 0) captions.wake(false);
    }
    const looks = report ? [report.at, report.written, report.away, report.no_server, report.now?.sha256, report.now?.text.length, report.given_up_total, report.retrying].join() : '';
    if (looks === this.#looked && !changed) return;
    this.#looked = looks;
    this.#emit();
  }

  /** Something the owner should know, shown inside the window. */
  tell(words: string) {
    this.#said = words;
    this.#emit();
  }

  /** The Instagram session of this app has a login, or has none. */
  signedIn(value: boolean) {
    this.#signedIn = value;
    this.#emit();
  }

  /** What the engine tells while it works. */
  readonly live: Live = {
    photo: ({ post, slide, step, picture, person, outline, posted, sha256 }) => {
      const address = picture ? this.#pictures?.live(picture) : undefined;
      const id = `${post}:${slide}`;
      const at = posted === null ? NaN : Date.parse(posted);
      const shown = this.#photos.photo({
        id,
        slide,
        step,
        ...(address ? { picture: address } : {}),
        ...(person === null ? {} : { person }),
        ...(outline ? { outline } : {}),
        ...(Number.isFinite(at) ? { posted: at } : {}),
        ...(sha256 ? { sha256 } : {}),
      });
      const profile = this.#state?.run.progress?.profile;
      if (shown && (person !== null || step === 'no_person')) this.#judged?.add(id, this.#pictures?.read(shown), person ?? 0, step === 'no_person');
      if (step === 'sent') {
        this.#sentAt = Date.now();
        if (shown && profile && this.#pictures) this.#photos.moved(shown, this.#pictures.keep(profile, shown, sha256 ?? undefined));
        if (profile) this.#collections.saved(profile, this.#collection);
        this.#calls = 0;
        this.host?.captions?.wake(true);
      }
      this.#count(this.#counting !== undefined);
      this.#emit();
    },
    pause: (news) => {
      this.#photos.pause(news);
      this.#emit();
    },
  };

  view(): AppView {
    const state = this.#state ?? this.host!.controller.state;
    const picture = (sha256: string) => this.#pictures?.named(sha256);
    const beside: Beside = {
      report: this.host?.captions?.report(),
      names: this.#own.settings.names,
      picture,
      waiting: this.#library.counts?.waiting,
      today: this.#library.counts?.written_today,
    };
    const computers = captionsView(state, beside)?.computers;
    const view = viewFromState(state, {
      said: this.#said,
      live: this.#photos.view(Date.now(), picture, (slot) => {
        const { name = '', seconds } = computers?.find((computer) => computer.slot === slot) ?? {};
        return { name, ...(seconds === undefined ? {} : { seconds }) };
      }),
      directory: this.#directory.profiles,
      computer: COMPUTER,
      beside,
      away: this.#outage.away,
    });
    for (const choice of view.engine?.choices ?? []) {
      const face = choice.name && this.#pictures?.faces()[choice.name];
      if (face) choice.face = face;
      const last = choice.name ? this.#collections.last(choice.name) : undefined;
      if (last) choice.last = last;
    }
    const { autoResume, notify, ticker } = this.#own.settings;
    view.settings = { ...view.settings, autoResume, notify, ticker };
    // The time of the collection, and of this run since it was last added up.
    delete view.run.startedAt;
    if (this.#counting !== undefined) view.run.startedAt = this.#counting;
    const elapsed = this.#collection ? this.#collections.of(this.#collection).elapsed : 0;
    if (elapsed > 0) view.run.elapsed = elapsed;
    const { choice } = this.#library;
    const now = this.#library.choosing ?? choice?.choice;
    const running = ['working', 'waiting'].includes(view.run.state);
    const work = this.#collection && (running || view.engine.unfinished) ? this.#collections.of(this.#collection).choice : undefined;
    if (choice && now)
      view.choice = {
        choice: now,
        ...(work ? { work } : {}),
        ...(work && work !== now ? { note: choiceNote(work, running, state.mode === 'all') } : {}),
        busy: this.#library.choosing !== undefined,
        line: { now: choice.choice === 'person' ? choice.person_from : choice.any_trace_from, person: choice.person_from },
        ...(this.#judged?.view(choice) ?? { examples: [], judged: { all: 0, any_trace: 0, person: 0 } }),
      };
    const { speed, speeding } = this.#library;
    if (speed) view.speed = { ...speed, speed: speeding ?? speed.speed, busy: speeding !== undefined };
    if (this.#trial?.view) view.trial = { ...this.#trial.view };
    if (this.#signedIn !== undefined) view.signedIn = this.#signedIn;
    // A page that is only read further, after a pause, is there from the start.
    view.engine.pageOpen = this.#page === 'open' || (view.run.profile !== undefined && state.browser.address.includes(`/${view.run.profile}/`)) || view.engine.instagram === 'needed';
    if (this.#switching && view.engine) view.engine.switching = true;
    if (this.#pictures) view.faces = this.#pictures.faces();
    if (this.#serverVersion) view.serverVersion = this.#serverVersion;
    const update = this.#updater?.view();
    if (update) view.update = update;
    // Half done, the host shows computers it has not accepted yet.
    if (this.#held && view.engine) view.engine.captions = { ...this.#held, locked: true };
    return view;
  }

  /** The photos of the last trial, and those that were not saved lately, which the server has
   * not. The highest score first. */
  trial(): readonly Judgement[] {
    if (!this.#trial?.photos.length) return [];
    return [...this.#trial.photos, ...(this.#judged?.dropped ?? [])].sort((a, b) => b.score - a.score);
  }

  /** The same for the command line: the numbers of the photos on the server instead of their
   * pictures, and what the line `from` would save of them beside the present one. */
  trialInNumbers(from?: number) {
    const { choice, trial } = this.view();
    const line = choice?.line;
    const photos = this.trial();
    return {
      trial,
      line,
      ...(line ? { counts: compare(photos, line.now, from ?? line.now) } : {}),
      photos: photos.map(({ src, score }) => ({ photo: photoOf(src) ?? null, score })),
    };
  }

  async command(command: Command): Promise<CommandAnswer> {
    // The screen asks for this by itself, so it leaves the last answer where it is.
    if (command.type !== 'caption-refresh') {
      this.#said = undefined;
    }
    const waited = !!this.#outage.away;
    if (DECIDES.includes(command.type)) {
      this.#takesUp = this.#putsAside = false;
      this.#outage.forget();
    }
    switch (command.type) {
      case 'dismiss':
        this.#emit();
        return DONE;
      case 'update-now':
        if (!this.#updater?.view()?.now) return NOTHING;
        this.#updater.install();
        return DONE;
      case 'auto-resume':
        return this.#keep(() => this.#own.change({ autoResume: command.on }));
      case 'notify':
        return this.#keep(() => this.#own.change({ notify: command.on }));
      case 'ticker':
        return this.#keep(() => this.#own.change({ ticker: command.on }));
      case 'caption-name':
        return this.#keep(() => this.#own.name(command.address, command.name));
      case 'caption-retry': {
        const { captions } = this.host ?? {};
        if (!captions || (command.photos === null && !captions.report()?.given_up_total)) return NOTHING;
        const asked = captions.retry(command.photos);
        this.#emit();
        return asked ? DONE : NOTHING;
      }
      case 'photo-choice': {
        if (!this.#library.choice || this.#library.choosing) return NOTHING;
        const refused = await this.#library.choose(command.choice, command.from);
        const answer = refused ? this.#refuse(refused) : DONE;
        if (!refused && command.from !== undefined) this.#said = '기준을 바꿨습니다. 다음에 시작하는 수집부터 이 선으로 받습니다.';
        this.#emit();
        return answer;
      }
      case 'speed': {
        if (!this.#library.speed || this.#library.speeding) return NOTHING;
        const refused = await this.#library.chooseSpeed(command.speed);
        const answer = refused ? this.#refuse(refused) : DONE;
        this.#emit();
        return answer;
      }
      case 'photo-trial':
        if (!this.host?.controller.enrolled) {
          const { title, youCan } = TRIALS['app_not_connected']!;
          const answer = this.#refuse(`${title}. ${youCan}`, 'not_connected');
          this.#emit();
          return answer;
        }
        return this.#trial?.start(command.count) ? DONE : NOTHING;
      case 'photo-trial-stop':
        return this.#trial?.stop() ? DONE : NOTHING;
      case 'pause':
      case 'stop':
      case 'cancel-wait':
        this.#own.change({ working: false });
        // Nothing runs while the server is away. Not going on by itself is all there is to do.
        if (waited && command.type !== 'stop') {
          this.#emit();
          return DONE;
        }
    }
    if (chooses(command)) return this.#choose(command);
    if (!changesCaptions(command)) return this.#run(command);
    // The computers belong to the archive of the server. The two systems keep something else
    // before there is one, so this asks the connection and not them.
    if (command.type !== 'caption-check' && this.host && !this.host.controller.enrolled) {
      const answer = this.#refuse('앱이 아직 서버에 연결되지 않았습니다. 설정에서 연결한 뒤 다시 해 주세요.', 'not_connected');
      this.#emit();
      return answer;
    }
    if (this.#waiting++ === 0) this.#held = this.host && this.view().engine?.captions;
    this.#emit();
    const answer = this.#captions
      .then(() => this.#run(command))
      .finally(() => {
        if (--this.#waiting === 0) this.#held = undefined;
        this.#emit();
      });
    this.#captions = answer.catch(() => undefined);
    return answer;
  }

  /** New photos of every active profile, or the unfinished work if there is some. */
  async collectAll(ask = (command: Command) => this.command(command)) {
    const unfinished = () => Boolean(this.host && this.view().engine.unfinished);
    if (unfinished() || (await ask({ type: 'all-profiles' })).ok || unfinished()) await ask({ type: 'collect' });
  }

  /** Stopped work never stands in the way: it is put aside, and goes on when chosen again. */
  async #choose(command: Choose): Promise<CommandAnswer> {
    const controller = this.host?.controller;
    if (!controller || this.#switching) return NOTHING;
    const refuse = (words: string) => {
      this.#emit();
      return this.#refuse(words);
    };
    if (controller.state.run.phase === 'stopping') {
      await this.#settled();
      if (this.#switching) return NOTHING;
    }
    if (['starting', 'working', 'stopping'].includes(controller.state.run.phase))
      return refuse('받는 중에는 바꿀 수 없습니다. 일시정지한 뒤 골라 주세요.');
    const chosen = () => hostCommands(controller.state, command).length === 0;
    if (chosen()) return DONE;
    if (controller.state.run.retryAt !== undefined) return refuse(RESTS);
    this.#switching = true;
    this.#emit();
    try {
      await this.#settled();
      const unlisted =
        this.#listStale && command.type === 'select-profile' && !controller.state.profiles.some(({ username }) => username === command.name);
      // The work may have been settled since the last look, or the profile was added only now.
      if ((controller.state.recovery.current && !controller.state.recovery.canSave) || unlisted) {
        await controller.execute({ type: 'refresh-profiles' });
        await this.#settled();
      }
      // The work that was read just now may be of this very profile.
      if (chosen()) return DONE;
      const { current, canSave } = controller.state.recovery;
      if (current && !canSave)
        return refuse(
          controller.state.connection.phase === 'ready'
            ? '아직 저장을 마무리하지 못한 사진이 있습니다. 계속을 눌러 끝낸 뒤 다른 프로필을 골라 주세요.'
            : controller.state.connection.situation === 'server_unread'
              ? '서버의 답을 읽지 못해 하던 일을 옮겨 둘 수 없습니다. 잠시 뒤 다시 골라 주세요.'
              : '서버에 닿지 않아 하던 일을 옮겨 둘 수 없습니다. 연결되면 다시 골라 주세요.',
        );
      const answer = await this.#run(command);
      await this.#settled();
      this.#state = structuredClone(controller.state);
      return answer;
    } finally {
      this.#switching = false;
      this.#emit();
    }
  }

  async #settled() {
    const controller = this.host!.controller;
    const end = Date.now() + SETTLE;
    while (controller.busy && Date.now() < end) await new Promise((done) => setTimeout(done, 50));
  }

  /** Changes what this app itself keeps. */
  #keep(change: () => void): CommandAnswer {
    change();
    this.#emit();
    return DONE;
  }

  /** Says why not, on the screen and to whoever asked. */
  #refuse(message: string, code: CommandAnswer['code'] = 'refused'): CommandAnswer {
    this.#said = message;
    return { ok: false, code, message };
  }

  /** A wait for a limit may be over with a faster speed. The server decides that anew. */
  async #lookAgain() {
    if (this.host?.controller.state.run.waitReason !== 'pace_limit') return;
    await this.#run({ type: 'cancel-wait' });
    await this.#run({ type: 'resume' });
  }

  async #run(command: Command): Promise<CommandAnswer> {
    const controller = this.host?.controller;
    if (controller && ['collect', 'resume', 'retry', 'check-connection', 'enroll', 'switch-account'].includes(command.type)) {
      // Nothing cuts a rest short except the owner's cancelling it.
      if (['collect', 'resume', 'retry'].includes(command.type) && controller.state.run.retryAt !== undefined) {
        const answer = this.#refuse(RESTS);
        this.#emit();
        return answer;
      }
      // Reading the profiles or an end of a run may still go on for a moment.
      if (!['starting', 'working'].includes(controller.state.run.phase)) await this.#settled();
      // The server was away at the last look, and may be back since.
      const { phase, bootstrapSelected } = controller.state.connection;
      if (['collect', 'resume', 'retry'].includes(command.type) && phase === 'error' && bootstrapSelected) {
        await controller.execute({ type: 'check-connection' });
        await this.#settled();
        if (controller.state.connection.phase !== 'ready') {
          const answer = this.#refuse('서버에 닿지 않아 시작할 수 없습니다. 연결되면 다시 해 주세요.');
          this.#emit();
          return answer;
        }
      }
    }
    const requests = controller ? hostCommands(controller.state, command) : [];
    if (!controller || !requests.length) return NOTHING;
    let answer = DONE;
    // Without the settings the first request only reads them.
    let unread = changesCaptions(command) && !['caption-refresh', 'caption-check'].includes(command.type) &&
      !readsCaptions(controller.state);
    for (const [index, entry] of requests.entries()) {
      // The second half of a choice needs the stopped work out of the way.
      if (chooses(command) || (!changesCaptions(command) && (index > 0 || typeof entry === 'function'))) await this.#settled();
      const request = typeof entry === 'function' ? entry(controller.state) : entry;
      // There is nothing left to put aside.
      if (!request && command.type === 'stop') {
        this.#putsAside = controller.busy;
        if (index === 0 && !this.#putsAside) answer = NOTHING;
        break;
      }
      const reply = request && (await controller.execute(request, command.type === 'switch-account' && command.confirmed));
      // What the look found says better why there is no first setup.
      if (!request && unread) break;
      if (reply?.ok && index > 0) unread = false;
      if (!reply?.ok) {
        // The hosts answer about captions in English, so the screen has its own sentence.
        answer = this.#refuse(
          reply?.message === 'captions_setup_failed'
          ? problemWords('captions_setup_failed')
          : changesCaptions(command)
          ? '캡션 컴퓨터를 확인하지 못했습니다. 주소와 모델 이름, 그 컴퓨터가 켜져 있는지 살펴 보고 잠시 뒤 다시 해 주세요.'
          : chooses(command)
            ? '프로필을 바꾸지 못했습니다. 잠시 뒤 다시 골라 주세요.'
            : '지금은 할 수 없습니다. 하던 일이 끝난 뒤 다시 해 주세요.',
        );
        if (changesCaptions(command) && command.type !== 'caption-check') {
          for (const repair of captionRepair(controller.state)) await controller.execute(repair);
        }
        break;
      }
    }
    if (unread && answer.ok) {
      if (readsCaptions(controller.state)) answer = this.#refuse('캡션 설정을 이제 읽었습니다. 한 번 더 해 주세요.');
      else {
        const found = captionSetup(controller.state)?.state;
        const why = found && (found !== 'ready' ? problemWords(found) : `캡션을 아직 시작하지 않았습니다. 캡션 화면이나 ${'`muselens app captions setup`'}으로 먼저 시작해 주세요.`);
        answer = this.#refuse(why ?? '이 컴퓨터에는 캡션 프로그램이 아직 설치되지 않았습니다.', 'not_installed');
      }
    }
    // The host tells its news a moment later, and whoever asked looks at once.
    this.#state = structuredClone(controller.state);
    this.#emit();
    return answer;
  }

  /** Opens the sign-in when the work needs it, and goes on after it. */
  #guide({ run }: AppView) {
    const controller = this.host?.controller;
    if (!controller) return;
    const needed = run.situation === 'sign_in';
    if (RUNNING.includes(controller.state.run.phase) && !needed) this.#signIn.works(Date.now());
    if (controller.busy) return;
    const next = this.#signIn.next(needed, controller.state.browser.address);
    if (next === 'open') void controller.execute({ type: 'navigate', address: SIGN_IN });
    if (next === 'go-on') void this.#run({ type: 'resume' });
  }

  subscribe(listener: (view: AppView) => void) {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  }

  /** Something beside the host has news. */
  changed() {
    this.#emit();
  }

  close() {
    clearTimeout(this.#renewal);
    clearInterval(this.#looking);
    this.#trial?.close();
    this.#count(false);
    this.#collections.write();
    this.#listeners.clear();
  }

  #emit() {
    if (!this.host && !this.#state) return;
    const view = this.view();
    this.host?.setHandsOn(view.engine?.instagram === 'needed');
    for (const listener of this.#listeners) listener(view);
    this.#guide(view);
  }
}
