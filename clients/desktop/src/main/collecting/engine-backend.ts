import { COMPUTER } from '../../host/base/computer';
import { isActive } from '../../host/base/run-presentation';
import { ticks } from '../../host/base/ticks';
import type { Host, HostState, Live } from '../../host/base/types';
import { ownState } from '../../shared/computers';
import { mainAction, standsStill } from '../../shared/presentation';
import type { AppView, Command, CommandAnswer, Feature, ProfileRequest } from '../../shared/view';
import { TRIALS } from '../../../../../ui/src/words/situations';
import { Own } from '../base/own';
import { CaptionChanges } from '../captions/caption-changes';
import { changesCaptions } from '../captions/captions';
import { Collections } from '../photos/collections';
import type { Dropped } from '../photos/dropped';
import type { PhotoTrial } from '../photos/photo-trial';
import { PhotoFeed } from '../photos/photos';
import type { Pictures } from '../photos/pictures';
import { Review } from '../photos/review';
import { AppSettings, type AppSettingValues } from '../server/app-settings';
import { Computers } from '../server/computers';
import { Directory } from '../server/directory';
import { Faces } from '../photos/faces';
import { Health } from '../server/health';
import { Library } from '../server/library';
import { Telling } from '../server/telling';
import { ServerVersions } from '../server/versions';
import type { Updater } from '../upkeep/updater';
import { ByHand } from './by-hand';
import { ByRota } from './by-rota';
import { BySchedule } from './by-schedule';
import { CaptionWatch } from './caption-watch';
import { changesCaptionComputer, changesLibrary, changesSetting } from './changes';
import { SOON, askedAbout, askedInVain, problemWords } from './engine-view';
import { Followed } from './followed';
import { GoingOn, type Unfinished } from './going-on';
import { HostList } from './host-list';
import { InTurn } from './in-turn';
import { LivePhotos } from './live-photos';
import { Login } from './login';
import { chooses, DONE, nothing, Orders, type OwnersWord } from './orders';
import { COMMANDS, ELSEWHERE, OtherComputers } from './order-computer';
import { changesOwnComputer, stands, whyNot } from './own-computer';
import { OwnersPage } from './owners-page';
import type { Parts } from './parts';
import { isCutOff, noScreen, unconnected } from './refusals';
import { Rest } from './rest';
import { Said } from './said';
import { Schedule } from './schedule';
import { idle, works } from './standing';
import { goesBack, wayBack } from './way-back';
import { wholeView, type Known } from './whole-view';
import { say } from '../../shared/words/say';

const moved = () => say('The new address of the server is in use. It is the server that was connected before, so it does not have to accept this computer again.');
/** How often the program that writes captions is looked at. It only reads small files. */
const LOOK = 1_000;
const prepares = () => say('The settings are being fetched from the server. It starts as soon as they are here.');
/** The clocks of the server and of this computer differ, so this much earlier is the same time. */
const SAME = 5 * 60_000;
/** No address and no code of a server is longer. */
const ADDRESS = 512;
/** With these the owner decides about the work, so nothing planned before holds any more. */
const DECIDES: readonly Command['type'][] = ['collect', 'pause', 'resume', 'retry', 'stop', 'cancel-wait', 'select-profile', 'switch-profile', 'all-profiles', 'collect-chosen', 'switch-account', 'enroll', 'disconnect', 'open-instagram'];

/** With these the owner has something collected, so the turns of the sets come again too. */
const COLLECTS: readonly Command['type'][] = ['collect', 'resume', 'retry', 'collect-chosen'];

/** What is taken up at the start. What the owner paused waits for them. After a breakdown or an update, which the owner did
 * not end the app for, the setting does not count. */
function unfinished({ cutOff, state: { working, paused, everybody, chosen } }: Own, wanted: boolean): Unfinished {
  const takes = wanted || cutOff;
  return { work: takes && working, closed: !takes && working, turns: takes && !paused && (everybody === true || !!chosen?.left.length) };
}

export class EngineBackend {
  #listeners = new Set<(view: AppView) => void>();
  #state: HostState | undefined;
  readonly #said = new Said(() => this.#emit());
  readonly #known: Known;
  readonly #captions: CaptionChanges;
  host: Host | undefined;
  readonly #photos = new PhotoFeed();
  #phase = '';
  /** When the host last found the server away. */
  #lost = 0;
  readonly #versions: ServerVersions;

  readonly #updater: Updater | undefined;
  readonly #pictures: Pictures | undefined;
  /** Whose photos were shown last. */
  #whose: string | undefined;

  readonly #directory: Directory;
  readonly #hostList = new HostList(() => this.host);
  #running = false;

  readonly #library: Library;
  readonly #schedule: Schedule;
  /** What begins by itself. */
  readonly #comes: ByRota;
  readonly #health: Health;
  readonly #computers: Computers;
  readonly #faces: Faces;
  readonly #telling: Telling;
  readonly #others: OtherComputers;
  readonly #seen: () => boolean;
  readonly #dropped: Dropped | undefined;
  readonly #trial: PhotoTrial | undefined;
  readonly #settings: AppSettings;
  readonly #own: Own;
  readonly #collections: Collections;
  readonly #followed: Followed;
  readonly #goingOn: GoingOn;
  readonly #captionWatch: CaptionWatch;
  readonly #livePhotos: LivePhotos;
  readonly #orders: Orders;
  readonly #inTurn: InTurn;
  readonly #byHand = new ByHand();
  readonly #page: OwnersPage;
  readonly #login = new Login();
  readonly #rest = new Rest();
  /** The judged photos that the owner looks through. */
  readonly review: Review;
  readonly #ownComputer: Parameters<typeof changesOwnComputer>[1];
  readonly #report: () => Promise<boolean>;
  readonly #openServer: NonNullable<Parts['openServer']>;
  readonly #looking: ReturnType<typeof setInterval>;
  /** Until when the last seen wait for a limit goes. */
  #limited: string | undefined;

  constructor({ updater, ask = async () => ({ status: 0 }), askLibrary = async () => ({ status: 0 }), askVersion = async () => ({ status: 0 }), pictures, faces, judged, dropped, trial, settings = new AppSettings(), own = new Own(), collections = new Collections(), network = () => true, seen = () => true, room = async () => true, report = async () => false, openServer = async () => undefined, ordered = (command) => this.command(command), logs, renewed = false }: Parts = {}) {
    this.#updater = updater;
    this.#versions = new ServerVersions(askVersion, () => {
      this.#updater?.server(this.#versions.now.serverBuild);
      this.#emit();
    });
    this.#pictures = pictures;
    this.#dropped = dropped;
    this.#trial = trial;
    if (trial) trial.changed = () => this.#emit();
    settings.changed = () => this.#emit();
    this.#settings = settings;
    this.#own = own;
    this.#collections = collections;
    this.#report = report;
    this.#seen = seen;
    this.#openServer = openServer;
    const host = () => this.host;
    const changed = () => this.#emit();
    this.#followed = new Followed(collections, this.#photos);
    this.#orders = new Orders({
      host,
      // What makes way for other work was not stopped by its owner.
      command: (command) => this.#does(command),
      refuse: (words, code) => this.#said.refuse(words, code),
      read: (state) => {
        this.#state = structuredClone(state);
        // Or new work would show how far the last one got.
        this.#followed.follow(this.#state, this.#running);
      },
      trace: () => this.#trace(),
      prepared: (holds) => this.#prepared(holds),
      // The work needs the page, whoever asked for it to go on.
      begins: () => this.#byHand.end(),
      changed,
    });
    this.#inTurn = new InTurn({
      own,
      state: () => this.host?.controller.state,
      knows: () => this.#orders.knows(),
      choose: (command) => this.#orders.choose(command),
      run: (command, word) => this.#orders.run(command, word),
      letsGo: (beginning) => this.#orders.letsGo(beginning),
      changed,
      saved: () => this.#followed.saved(this.host?.controller.state.run),
    });
    this.#captions = new CaptionChanges({
      settings,
      own,
      state: () => (this.host?.controller.enrolled ? this.host.controller.state : undefined),
      list: () => (this.host ? this.view().engine?.captions : undefined),
      run: (command) => this.#orders.run(command),
      refuse: (words) => this.#said.refuse(words),
      quietly: (command) => this.#said.quietly(() => this.#orders.run(command)),
      sync: async () => {
        if (this.#phase === 'ready') await this.#settings.sync();
      },
      changed,
    });
    this.#goingOn = new GoingOn(unfinished(own, renewed || settings.values.auto_resume), {
      own,
      host,
      room,
      resume: async () => (await this.#orders.run({ type: 'resume' })).ok,
      next: () => (this.#inTurn.on ? this.#nextTurn() : undefined),
      changed,
    });
    this.#library = new Library(askLibrary, () => this.#emit(), () => this.#lookAgain(), () => this.#lookAgain(true));
    this.#schedule = new Schedule(askLibrary, () => this.#emit());
    const sets = new BySchedule({
      own,
      schedule: this.#schedule,
      turns: this.#inTurn,
      profiles: () => this.#directory.profiles ?? [],
      // What Instagram refused to the end is the owner's to start, so it is only tried again after a day.
      idle: () => (this.#stands() ? { unfinished: this.host?.controller.state.run.situation === 'gave_up' || (!this.#inTurn.over && this.view().engine.unfinished !== undefined) } : undefined),
      collect: (names) => this.#said.quietly(() => this.command({ type: 'collect-chosen', names: [...names] }, false)),
    });
    this.#comes = new ByRota({
      own,
      sets,
      turns: this.#inTurn,
      ask: askLibrary,
      draws: () => this.#schedule.draws,
      collects: () => !!this.#schedule.view?.mine.length || (this.#everything() && works(this.host)),
      idle: () => (this.#stands() ? { run: this.host?.controller.state.run.startedAt ?? '', unfinished: this.host?.controller.state.run.situation === 'gave_up' || this.view().engine.unfinished !== undefined } : undefined),
      waits: () => this.#waits(),
      everything: () => this.#everything(),
      visit: (name) => this.#said.quietly(() => this.#visits(name)),
      changed,
    });
    this.#captionWatch = new CaptionWatch({
      photos: this.#photos,
      library: this.#library,
      touched: () => this.#followed.touched(),
    });
    this.#livePhotos = new LivePhotos({
      photos: this.#photos,
      collections,
      followed: this.#followed,
      pictures,
      judged,
      dropped,
      sent: () => this.#captionWatch.sent(this.host),
    });
    this.#health = new Health(askLibrary, () => this.#emit(), () => this.#versions.again());
    this.#computers = new Computers(askLibrary, () => {
      const called = this.#computers.own;
      if (called) this.#own.change({ called });
      this.#others.follow();
      this.#emit();
    });
    this.#faces = new Faces(faces, askLibrary, changed);
    const can = (feature: Feature) => this.#versions.now.can?.includes(feature) ?? false;
    this.#others = new OtherComputers({
      ask: askLibrary,
      said: this.#said,
      computers: () => this.view().computers,
      refused: () => stands('order_computer', { host, can, said: this.#said }),
      why: whyNot,
      news: () => this.#computers.now(),
    });
    this.#telling = new Telling({
      own: this.#own,
      ask: askLibrary,
      heard: () => this.#phase === 'ready' && can('say_state'),
      state: () => ownState(this.view()),
      carry: async (order) => {
        const answer = await ordered(COMMANDS[order]);
        if (answer.ok) this.tell(ELSEWHERE[order]);
        return answer;
      },
    });
    this.#ownComputer = {
      ask: askLibrary,
      host,
      view: () => this.view(),
      can,
      others: this.#others,
      own,
      orders: this.#orders,
      said: this.#said,
      news: () => this.#computers.now(),
    };
    this.#looking = setInterval(() => this.#look(), LOOK);
    this.#looking.unref();
    this.#directory = new Directory(ask, (another) => {
      if (another) this.#hostList.changed();
      this.#emit();
    });
    this.review = new Review(trial, dropped, () => this.view());
    this.#page = new OwnersPage({
      host,
      byHand: this.#byHand,
      orders: this.#orders,
      inTurn: this.#inTurn,
      view: () => this.view(),
      collects: (command) => this.#collects(command),
      looksAgain: () => this.#lookAgain(),
      changed,
    });
    this.#known = {
      computer: COMPUTER,
      said: this.#said,
      own,
      settings,
      library: this.#library,
      directory: this.#directory,
      schedule: this.#schedule,
      health: this.#health,
      computers: this.#computers,
      versions: this.#versions,
      behind: () => this.#behind(),
      photos: this.#photos,
      collections,
      followed: this.#followed,
      goingOn: this.#goingOn,
      orders: this.#orders,
      inTurn: this.#inTurn,
      rota: this.#comes,
      rest: this.#rest,
      login: this.#login,
      byHand: this.#byHand,
      page: this.#page,
      captions: this.#captions,
      network,
      pictures,
      faces: this.#faces,
      judged,
      dropped,
      trial,
      updater,
      logs,
    };
  }

  async profiles(request: ProfileRequest) {
    const answer = await this.#directory.request(request);
    const { posts, slide } = request.body ?? {};
    const profile = (answer.body as { username?: string } | null | undefined)?.username;
    // From the screen or the command line alike.
    if (answer.status === 200 && profile && Array.isArray(posts) && typeof slide === 'number') this.#dropped?.asked({ profile, post: String(posts[0]), slide });
    return answer;
  }

  publish = (state: HostState) => {
    this.#state = state;
    if (state.connection.phase === 'ready' && isCutOff(this.#said.words)) this.#said.words = undefined;
    this.#login.follow(state);
    this.#followed.follow(state, this.#running);
    this.#goingOn.follow(state);
    this.#inTurn.follow(state);
    this.#rest.follow(state);
    const whose = state.run.progress?.profile ?? (state.mode === 'one' ? state.selectedProfile : '');
    if (whose !== this.#whose) {
      this.#whose = whose;
      this.#photos.show(this.#pictures?.latest(whose) ?? []);
    }
    const vain = askedInVain(state);
    if (vain !== undefined) this.#own.change({ unconnected: vain ?? undefined });
    const { phase } = state.connection;
    if (phase === 'enrolling') this.#own.change({ left: undefined });
    // Each time the connection is found good, as the server may have been renewed meanwhile.
    if (phase === 'ready' && this.#phase !== 'ready') {
      void this.#directory.read();
      void this.#library.begin();
      void this.#schedule.begin();
      this.#health.again();
      this.#computers.again();
      this.#faces.again();
      this.#telling.again();
      this.#own.change({ left: undefined });
      this.#versions.begin();
      void this.#settings.connected();
      if (this.#phase === 'enrolling' && state.connection.moved) this.tell(moved());
    }
    if (phase === 'enrolling' && this.#phase !== 'enrolling') this.#settings.connects();
    if (phase === 'error' && this.#phase !== 'error') this.#lost = ticks.now();
    this.#phase = phase;
    if (!this.#byHand.on) this.#goingOn.takeUp(state);
    // A run that ended has changed the counts and the last checks.
    const running = isActive(state.run);
    if (this.#running && !running) void this.#directory.read();
    this.#running = running;
    this.#hostList.look();
    if (phase === 'ready') this.#updater?.connected();
    this.#updater?.consider();
    this.#emit();
    // A wait at the start is told a little later, and nothing else may happen until then.
    if (state.run.claimWait) setTimeout(this.#emit.bind(this), SOON).unref();
  };

  /** What the program that writes captions tells, and what the server counts. */
  #look() {
    const { host } = this;
    if (!host) return;
    const { state } = host.controller;
    this.#orders.putAside(host);
    if (this.#byHand.on) {
      if (this.#byHand.forgotten(host)) void this.#page.giveBack();
      else this.#emit();
    } else this.#goingOn.takeUp(state);
    this.#goingOn.reconnect(state, () => !this.#orders.switching && !this.#captions.busy && idle(host.controller.state) && !host.controller.busy, this.#health.well);
    void this.#trace();
    const limited = state.run.waitReason?.startsWith('pace_') ? state.run.retryAt : undefined;
    if (limited && limited !== this.#limited) this.#library.speedAgain();
    this.#limited = limited;
    // Also while the connection is lost, as the answer says what of the server is away.
    if (host.controller.enrolled) void this.#health.look();
    if (host.controller.enrolled && this.#seen()) void this.#computers.look();
    void this.#telling.look();
    if (this.#phase === 'ready') {
      this.#captions.follow();
      void this.#library.look();
      void this.#comes.look();
      if (this.#seen()) this.#faces.look();
      // Another computer or the administrator may have changed the settings.
      if (this.#versions.look()) void this.#settings.sync();
    }
    if (this.#captionWatch.look(host, this.#running, this.#phase === 'ready')) this.#emit();
  }

  /** What each computer does just now, also while nobody looks at the window. Nothing with a server from before this. */
  async computers() {
    if (this.host?.controller.enrolled) await this.#computers.now();
    return this.view().computers;
  }

  /** Where the picture of each profile is from, after the server was asked for new ones. */
  async faces() {
    const told = this.#phase === 'ready' && (await this.#faces.now());
    if (!this.#directory.profiles) await this.#directory.read();
    const [server, own] = [this.#faces.over(), this.#pictures?.faces() ?? {}];
    const from = (name: string) => (server[name] ? 'server' : own[name] ? 'computer' : null);
    return { told, faces: (this.#directory.profiles ?? []).map(({ username, folder }) => ({ profile: username, folder, from: from(username) })) };
  }

  /** Something the owner should know, shown inside the window. */
  tell(words: string) {
    this.#said.tell(words);
  }

  /** The Instagram session of this app has a login, or has none. */
  signedIn(value: boolean) {
    this.#login.is(value);
    this.#emit();
  }

  /** What the engine tells while it works. */
  readonly live: Live = {
    photo: (news) => {
      this.#livePhotos.photo(news, this.#state?.run.progress?.profile);
      this.#followed.count();
      this.#emit();
    },
    pause: (news) => {
      this.#photos.pause(news);
      this.#emit();
    },
  };

  view(): AppView {
    return wholeView(this.#known, { state: this.#state ?? this.host!.controller.state, host: this.host, connected: this.#phase === 'ready', lost: this.#lost });
  }

  /** So often the owner decided what is collected. */
  #pressed = 0;
  /** `byOwner`: they want it just now. The day of a set of profiles begins by itself. */
  async command(command: Command, byOwner = true): Promise<CommandAnswer> {
    if (byOwner && DECIDES.includes(command.type)) this.#pressed++;
    const pressed = this.#pressed;
    if (command.type === 'stop') {
      const all = this.#comes.on;
      this.#comes.leaves();
      const answer = await this.#does(command, byOwner);
      // They collected from all of them, so that is what Collect begins once more.
      if (all) void this.#orders.settled().then(async () => {
          if (this.#stands() && !this.#comes.on) await this.#orders.choose({ type: 'all-profiles' });
        });
      // Between two visits nothing runs. That no other one begins is all there is to do.
      return all && answer.code === nothing().code ? DONE : answer;
    }
    // Nothing is waited for without need, or a pause right after this would be overlooked.
    const drawn = byOwner && this.#wantsDrawn(command);
    const draws = typeof drawn === 'object' ? await drawn : drawn;
    // They wanted something else while the server was asked.
    if (pressed !== this.#pressed) return nothing();
    if (draws) return this.#draws();
    if (command.type === 'begin-now') return this.#beginsNow(command, byOwner);
    if (byOwner && command.type === 'select-profile' && this.#orders.takes(command)) this.#comes.picked();
    return this.#does(command, byOwner);
  }
  /** Collect and Continue are about all profiles, which the server draws. A visit that was paused goes on as it is. */
  #wantsDrawn({ type }: Command): boolean | Promise<boolean> {
    if (type !== 'collect' && type !== 'resume' && type !== 'retry') return false;
    const { run } = this.host?.controller.state ?? {};
    if (!run || isActive(run) || (type !== 'collect' && run.retryAt !== undefined)) return false;
    const over = this.#own.state.chosen?.visit === true && this.#inTurn.over;
    if (!this.#comes.begins && !this.#everything() && !(type === 'collect' && over)) return false;
    // It may not have said yet whether it draws, or its owner has just turned that on.
    if (this.#schedule.draws !== true && this.#phase === 'ready' && this.#versions.now.can?.includes('ask_rota')) return this.#schedule.begin().then(() => this.#schedule.draws === true);
    return this.#schedule.draws === true;
  }
  /** The day begins here, and with it what stands still, as by the button beside it. */
  async #beginsNow(command: Command, byOwner: boolean): Promise<CommandAnswer> {
    const stood = standsStill(this.view().run);
    const answer = await this.#does(command, byOwner);
    const next = stood && answer.ok && standsStill(this.view().run) && mainAction(this.view());
    return next ? this.command(next.command) : answer;
  }
  /** All profiles, in the order that the server draws them. */
  async #draws(): Promise<CommandAnswer> {
    this.#own.change({ paused: undefined });
    this.#said.clear();
    await this.#comes.takesPart();
    this.#emit();
    return DONE;
  }
  async #does(command: Command, byOwner = true): Promise<CommandAnswer> {
    const { type } = command;
    const { paused } = this.#own.state;
    if (type === 'pause') this.#own.change({ paused: true });
    else if (COLLECTS.includes(type)) this.#own.change({ paused: undefined });
    const answer = type === 'resume' && paused ? await this.#endsPause(command) : await this.#follows(command, byOwner);
    // Without other work a pause is about the turns that are to come.
    const turns = type === 'pause' && this.#comes.any;
    if (!answer.ok && !turns && (type === 'pause' || COLLECTS.includes(type))) this.#own.change({ paused });
    this.#emit();
    return turns && answer.code === nothing().code ? DONE : answer;
  }
  /** Goes on with what was paused, also between two profiles. Without any, the turns begin again when they come. */
  async #endsPause(command: Command): Promise<CommandAnswer> {
    if (this.host && this.view().engine.unfinished) return this.#follows(command);
    if (this.#inTurn.on) return this.#follows({ type: 'collect' });
    return this.#comes.any ? DONE : this.#follows(command);
  }

  async #follows(command: Command, byOwner = true): Promise<CommandAnswer> {
    const word: OwnersWord | undefined = byOwner ? { asked: true } : undefined;
    // What another computer has is refused before anything here ends for it.
    const asked = this.#orders.takes(command) && this.#schedule.asks(command, this.#directory.profiles ?? [], (name) => this.#orders.stopped(name));
    const why = typeof asked === 'object' ? await asked : asked;
    if (why) return this.#said.refuse(why);
    const back = goesBack(command, this.#said.undo) ? (this.#said.undo.done ?? say('It is as it was before the change.')) : wayBack(command, this.#library);
    // The screen asks for this by itself, so it leaves the last answer where it is.
    if (command.type !== 'caption-refresh') {
      this.#said.clear();
    }
    // The host tells its news a moment later, and what the owner decides is about the work as it is.
    if (DECIDES.includes(command.type) && this.host) this.#goingOn.follow(this.host.controller.state);
    const waited = !!this.#goingOn.away || this.#orders.beginning;
    // A choice that comes while another one is carried out is refused, and does not end that one.
    const taken = this.#orders.takes(command);
    if (DECIDES.includes(command.type)) {
      this.#goingOn.decided();
      // Asked for once more, the next of several profiles is already about to begin.
      if (taken && !(command.type === 'collect' && this.#inTurn.between)) this.#orders.decided();
    }
    const held = taken ? this.#inTurn.decided(command) : undefined;
    const changes =
      changesSetting(command, (name, value) => this.#set(name, value)) ??
      changesLibrary(command, back, { library: this.#library, host: () => this.host, said: this.#said, rest: this.#rest }) ??
      changesCaptionComputer(command, this.#captions, this.host, () => this.#emit()) ??
      changesOwnComputer(command, this.#ownComputer);
    if (changes) return changes;
    switch (command.type) {
      case 'dismiss':
        this.#emit();
        return DONE;
      case 'files-seen':
        if (!this.#own.state.unread) return nothing();
        this.#own.change({ unread: undefined });
        this.#emit();
        return DONE;
      case 'update-now':
        if (!this.#updater?.view()?.now) return nothing();
        this.#updater.install();
        return DONE;
      case 'update-look':
        return this.#updater?.check() ? DONE : nothing();
      case 'enroll':
        if (command.code.length > ADDRESS) return this.#said.refuse(problemWords('connection_code'));
        break;
      case 'report':
        if (!(await this.#report())) return this.#said.refuse(say('The diagnostic report could not be made. Check that the disk of this computer has free space.'), 'failed');
        this.#said.words = say('The diagnostic report was made and is shown in its folder. The file is only on this computer.');
        this.#emit();
        return DONE;
      case 'server-screen': {
        const instead = await this.#openServer(command.screen);
        return instead ? this.#said.refuse(...noScreen(instead)) : DONE;
      }
      case 'schedule': case 'schedule-left': {
        const { ok, words } = await this.#schedule.changes(command, this.#directory.profiles ?? []);
        if (ok) this.tell(words);
        return ok ? DONE : this.#said.refuse(words);
      }
      case 'change-chosen': return this.#inTurn.change(command);
      case 'photo-trial':
        if (!this.host?.controller.enrolled) {
          const { title, youCan } = TRIALS['app_not_connected']!;
          return this.#said.refuse(`${title}. ${youCan}`, 'not_connected');
        }
        return this.#trial?.start(command.count) ? DONE : nothing();
      case 'photo-trial-stop': return this.#trial?.stop() ? DONE : nothing();
      case 'open-instagram': return this.#page.lend(waited);
      case 'close-instagram': return this.#byHand.on ? this.#page.giveBack() : nothing();
      case 'pause':
      case 'stop':
      case 'cancel-wait':
        this.#byHand.stands();
        this.#own.change({ working: false });
        // Nothing runs while the server is away or before it begins. That it does not is all there is to do.
        if (waited && command.type !== 'stop' && !works(this.host)) {
          this.#emit();
          return DONE;
        }
    }
    if (held) {
      this.#emit();
      return held;
    }
    if (command.type === 'collect') return this.#collects(command, word);
    if (command.type === 'switch-profile') return this.#orders.switchTo(command.name);
    if (command.type === 'collect-chosen') {
      const free = await this.#orders.makesWay(command);
      return free.ok ? this.#inTurn.these(command.names, word) : free;
    }
    if (chooses(command)) return this.#orders.choose(command);
    // Only the owner's own press says whose it is, and nothing that goes on by itself comes this way.
    if (!changesCaptions(command)) return this.#orders.run(command, { asked: true, sameProfile: command.type === 'resume' ? askedAbout(this.view()) : undefined });
    // The computers belong to the archive of the server. The two systems keep something else
    // before there is one, so this asks the connection and not them.
    if (command.type !== 'caption-check' && this.host && !this.host.controller.enrolled) {
      return this.#said.refuse(...unconnected());
    }
    const answer = await this.#captions.ask(command);
    // Often nothing is different afterwards, and whoever asked should know that it was done.
    if (command.type === 'caption-check' && answer.ok) {
      this.#said.words = say('The caption computers were checked again just now.');
      this.#emit();
    }
    return answer;
  }

  /** The app was closed between two of several profiles. */
  async #nextTurn() {
    if (this.#own.state.everybody && !(await this.#orders.choose({ type: 'all-profiles' })).ok) return false;
    return (await this.#collects({ type: 'collect' })).ok;
  }

  /** One share of what the server drew. What waits is put aside, and goes on when its profile has its next turn. */
  async #visits(name: string): Promise<CommandAnswer> {
    if (this.host) this.#goingOn.follow(this.host.controller.state);
    this.#goingOn.decided();
    this.#orders.decided();
    const free = await this.#orders.makesWay({ type: 'collect-chosen', names: [name], switch: true });
    if (!free.ok || this.#own.state.paused || !this.#comes.on) return free.ok ? nothing() : free;
    return this.#inTurn.these([name], undefined, true);
  }
  /** The present work, or what would begin, is about all profiles. */
  #everything() {
    const { mode, recovery } = this.host?.controller.state ?? {};
    return !!this.#own.state.everybody || (recovery?.current ? recovery.current.profile_username === null : mode === 'all');
  }
  /** Work that waits for a limit or a rest. While only its list waits, another profile may have posts that are due. */
  #waits() {
    const { run } = this.host?.controller.state ?? {};
    if (!run || run.retryAt === undefined || isActive(run) || this.#byHand.on || this.#orders.beginning || this.#orders.switching) return undefined;
    const { speed } = this.#library;
    const posts = Date.parse(speed?.posts_from ?? '');
    return { run: run.startedAt ?? '', reason: run.waitReason ?? '', until: run.retryAt, lists: run.waitReason === 'pace_limit' && run.progress?.phase === 'discovery' && speed !== undefined && !(posts > Date.now()) };
  }

  /** Without waiting for anything first, or a pause right after this would be overlooked. */
  #collects(command: Command, word?: OwnersWord) {
    return this.#inTurn.begin(word) ?? this.#orders.run(command, word);
  }

  /** The first work of a new app begins with the settings of its server, and says so if they take long. */
  async #prepared(holds: () => boolean) {
    const late = () => this.#said.words !== prepares() && this.tell(prepares());
    const here = await this.#settings.received({ holds, late });
    if (this.#said.words === prepares()) {
      this.#said.clear();
      this.#emit();
    }
    return here;
  }

  /** New photos of every active profile, or the unfinished work if there is some. */
  async collectAll(ask = (command: Command) => this.command(command)) {
    const unfinished = () => Boolean(this.host && this.view().engine.unfinished);
    if (this.#schedule.draws && !this.#own.state.rota?.on) this.#own.change({ rota: { on: true } });
    if (unfinished() || (await ask({ type: 'all-profiles' })).ok || unfinished()) await ask({ type: 'collect' });
  }

  /** No work goes on, waits or is about to begin, and nobody uses the page. */
  #stands() {
    const run = this.host?.controller.state.run;
    const begins = this.#orders.beginning || this.#orders.switching || this.#goingOn.away || this.host?.controller.busy;
    return !!run && !isActive(run) && run.retryAt === undefined && !this.#inTurn.between && !this.#byHand.on && !begins && this.#phase === 'ready';
  }

  /** It counts at once, and the server hears of it now or when it is there again. */
  #set<N extends keyof AppSettingValues>(name: N, value: AppSettingValues[N]): CommandAnswer {
    this.#settings.change(name, value);
    if (this.#phase === 'ready') void this.#settings.sync();
    void this.#trace();
    this.#emit();
    return DONE;
  }

  /** The host writes the detailed records itself, and changes that only between two jobs. A rest is such a time. */
  async #trace() {
    const controller = this.host?.controller;
    const extensiveTracing = this.#settings.values.detailed_tracing;
    if (!controller || controller.busy || isActive(controller.state.run) || controller.state.preferences.extensiveTracing === extensiveTracing) return;
    await controller.execute({ type: 'preferences', changes: { extensiveTracing } });
  }

  /** The server works with this app, but is from before something that the app asks it for. */
  #behind() {
    return this.#health.behind || this.#settings.behind || this.#library.behind || this.#schedule.behind;
  }

  /** A wait for a limit or a rest may be over with a faster speed or developer mode. The server decides that anew. */
  async #lookAgain(first = false) {
    const { waitReason = '', retryAt = '' } = this.host?.controller.state.run ?? {};
    const refused = waitReason === 'pace_slow_down';
    if (!refused && !['pace_limit', 'pace_rest'].includes(waitReason)) return;
    // The hours may have made the wait after a refusal longer, and the app may have been closed when
    // something changed. The time that the server names is never before the end of a refusal.
    const from = this.#library.speed?.posts_from;
    if ((refused || first) && from && Date.parse(from) > Date.parse(retryAt) - SAME) return;
    // Nothing takes the page away from the owner.
    if (this.#byHand.on) return this.#byHand.looksLater();
    await this.#orders.run({ type: 'cancel-wait' });
    await this.#orders.run({ type: 'resume' });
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
    this.#hostList.close();
    clearInterval(this.#looking);
    this.#trial?.close();
    this.#followed.count(false);
    this.#collections.write();
    this.#listeners.clear();
  }

  #emit() {
    if (!this.host && !this.#state) return;
    const view = this.view();
    this.host?.setHandsOn(view.engine?.instagram === 'needed', this.#byHand.on && view.engine.byHand === 'open');
    for (const listener of this.#listeners) listener(view);
    this.#page.guide(view);
  }
}
