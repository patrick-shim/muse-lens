import { hostname } from 'node:os';
import { join } from 'node:path';
import type { Host, HostState, Live } from '../host/types';
import { ticks } from '../host/ticks';
import { compare } from '../shared/line';
import type { AppView, Command, CommandAnswer, DroppedPhoto, Judgement, ProfileRequest, Step } from '../shared/view';
import { choiceNote } from '../shared/presentation';
import { TRIALS } from '../../../../server/generated/situations';
import { AppSettings, shown, type AppSettingValues } from './app-settings';
import type { Beside } from './captions';
import { CaptionChanges } from './caption-changes';
import { captionsView, changesCaptions } from './captions';
import { Collections } from './collections';
import { Directory } from './directory';
import { Schedule } from './schedule';
import type { Dropped } from './dropped';
import { SOON, askedAbout, askedInVain, byHealth, goesOnFrom, problemWords, viewFromState } from './engine-view';
import { Health } from './health';
import type { Judged } from './judged';
import { changePace, Library } from './library';
import { withoutNetwork } from './no-network';
import { Own } from './own';
import { showBegins, showElsewhere, showHours, showLists, showRefusal } from './refusal';
import { PhotoFeed } from './photos';
import { photoOf, type PhotoTrial } from './photo-trial';
import type { Pictures } from './pictures';
import { SIGN_IN } from '../host/instagram';
import { isActive } from '../host/run-presentation';
import { SignIn } from './sign-in';
import type { Updater } from './updater';
import { apart, ServerVersions } from './versions';
import { CLIENT_CONTRACT } from '../shared/release';
import { ByHand } from './backend/by-hand';
import { BySchedule } from './backend/by-schedule';
import { CaptionWatch } from './backend/caption-watch';
import { Followed } from './backend/followed';
import { GoingOn } from './backend/going-on';
import { InTurn } from './backend/in-turn';
import { LivePhotos } from './backend/live-photos';
import { chooses, DONE, NOTHING, Orders } from './backend/orders';
import type { Parts } from './backend/parts';
import { cutOff, isCutOff, UNCONNECTED } from './backend/refusals';
import { goesBack, wayBack } from './backend/way-back';

/** A first suggestion for the name on the server. */
const COMPUTER = hostname().replace(/\.local$/, '').slice(0, 64);
/** How often the program that writes captions is looked at. It only reads small files. */
const LOOK = 1_000;
/** No address and no code of a server is longer. */
const ADDRESS = 512;
/** With these the owner decides about the work, so nothing planned before holds any more. */
const DECIDES: readonly Command['type'][] = ['collect', 'pause', 'resume', 'retry', 'stop', 'cancel-wait', 'select-profile', 'switch-profile', 'all-profiles', 'collect-chosen', 'switch-account', 'enroll', 'open-instagram'];

/** What work does before it is known whether the account still rests. `stop` ends no rest either. */
const BEFORE_A_REST: readonly Step[] = ['prepare', 'find', 'stop'];

export class EngineBackend {
  #listeners = new Set<(view: AppView) => void>();
  #state: HostState | undefined;
  #said: string | undefined;
  #undo: AppView['undo'];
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
  readonly #signIn = new SignIn();

  readonly #directory: Directory;
  /** A profile was changed, here or elsewhere, and the host does not know yet. */
  #listStale = false;
  #renewal: ReturnType<typeof setTimeout> | undefined;
  #running = false;

  readonly #library: Library;
  readonly #schedule: Schedule;
  readonly #bySchedule: BySchedule;
  readonly #health: Health;
  readonly #judged: Judged | undefined;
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
  readonly #report: () => Promise<boolean>;
  readonly #logs: Parts['logs'];
  readonly #network: () => boolean;
  readonly #looking: ReturnType<typeof setInterval>;
  #signedIn: boolean | undefined;
  /** Instagram asks for the sign-in, and there was none since. */
  #asksSignIn = false;
  #loginSpent = false;
  /** Until when the last seen wait for a limit goes. */
  #limited: string | undefined;
  /** Until when the account rests, as last told. A pause does not end it. */
  #restsUntil = 0;
  /** Whether not even a list is read until then, whatever profile is chosen. */
  #asksNothing = false;

  constructor({ updater, ask = async () => ({ status: 0 }), askLibrary = async () => ({ status: 0 }), askVersion = async () => ({ status: 0 }), pictures, judged, dropped, trial, settings = new AppSettings(), own = new Own(), collections = new Collections(), network = () => true, room = async () => true, report = async () => false, logs }: Parts = {}) {
    this.#updater = updater;
    this.#versions = new ServerVersions(askVersion, () => this.#emit());
    this.#pictures = pictures;
    this.#judged = judged;
    this.#dropped = dropped;
    this.#trial = trial;
    if (trial) trial.changed = () => this.#emit();
    settings.changed = () => this.#emit();
    this.#settings = settings;
    this.#own = own;
    this.#collections = collections;
    this.#network = network;
    this.#report = report;
    this.#logs = logs;
    const host = () => this.host;
    const changed = () => this.#emit();
    this.#followed = new Followed(collections, this.#photos);
    this.#orders = new Orders({
      host,
      command: (command) => this.command(command),
      refuse: (words, code) => this.#refuse(words, code),
      read: (state) => {
        this.#state = structuredClone(state);
        // Or new work would show how far the last one got.
        this.#followed.follow(this.#state, this.#running);
      },
      trace: () => this.#trace(),
      // The work needs the page, whoever asked for it to go on.
      begins: () => this.#byHand.end(),
      changed,
    });
    this.#inTurn = new InTurn({
      own,
      state: () => this.host?.controller.state,
      knows: () => this.#orders.knows(),
      choose: (command) => this.#orders.choose(command),
      run: (command) => this.#orders.run(command),
      letsGo: (beginning) => this.#orders.letsGo(beginning),
      changed,
    });
    this.#captions = new CaptionChanges({
      settings,
      own,
      state: () => (this.host?.controller.enrolled ? this.host.controller.state : undefined),
      list: () => (this.host ? this.view().engine?.captions : undefined),
      run: (command) => this.#orders.run(command),
      refuse: (words) => this.#refuse(words),
      quietly: async (command) => {
        const said = this.#said;
        const answer = await this.#orders.run(command);
        this.#said = said;
        return answer;
      },
      sync: async () => {
        if (this.#phase === 'ready') await this.#settings.sync();
      },
      changed,
    });
    this.#goingOn = new GoingOn((settings.values.auto_resume || own.cutOff) && own.state.working, {
      own,
      host,
      room,
      resume: async () => (await this.#orders.run({ type: 'resume' })).ok,
      changed,
    });
    this.#library = new Library(askLibrary, () => this.#emit(), () => this.#lookAgain());
    this.#schedule = new Schedule(askLibrary, () => this.#emit());
    this.#bySchedule = new BySchedule({
      own,
      schedule: this.#schedule,
      turns: this.#inTurn,
      profiles: () => this.#directory.profiles ?? [],
      idle: () => (this.#stands() ? { unfinished: !this.#inTurn.over && this.view().engine.unfinished !== undefined } : undefined),
      collect: async (names) => {
        const said = this.#said;
        const answer = await this.command({ type: 'collect-chosen', names: [...names] });
        this.#said = said;
        return answer;
      },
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
    this.#looking = setInterval(() => this.#look(), LOOK);
    this.#looking.unref();
    this.#directory = new Directory(ask, (another) => {
      if (another) {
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

  #works() {
    const run = this.host?.controller.state.run;
    return !!run && (isActive(run) || run.retryAt !== undefined);
  }

  #quiet() {
    const state = this.host?.controller.state;
    return (
      state !== undefined &&
      !state.run.retryAt &&
      !['checking', 'enrolling'].includes(state.connection.phase) &&
      !isActive(state.run)
    );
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
    if (state.connection.phase === 'ready' && isCutOff(this.#said)) this.#said = undefined;
    const asks = state.run.situation === 'sign_in';
    if (asks !== this.#asksSignIn) this.#loginSpent = asks;
    this.#asksSignIn = asks;
    this.#followed.follow(state, this.#running);
    this.#goingOn.follow(state);
    this.#inTurn.follow(state);
    // Work that begins asks first, and is told of the rest once more.
    if (state.run.retryAt !== undefined) {
      this.#restsUntil = Date.parse(state.run.retryAt) || 0;
      // At a limit another profile can still have its list read. After a refusal nothing is asked.
      this.#asksNothing = !['pace_limit', 'app_update'].includes(state.run.waitReason ?? '');
    }
    const whose = state.run.progress?.profile ?? (state.mode === 'one' ? state.selectedProfile : '');
    if (whose !== this.#whose) {
      this.#whose = whose;
      this.#photos.show(this.#pictures?.latest(whose) ?? []);
    }
    const vain = askedInVain(state);
    if (vain !== undefined) this.#own.change({ unconnected: vain ?? undefined });
    const { phase } = state.connection;
    // Each time the connection is found good, as the server may have been renewed meanwhile.
    if (phase === 'ready' && this.#phase !== 'ready') {
      void this.#directory.read();
      void this.#library.begin();
      void this.#schedule.begin();
      this.#health.again();
      this.#versions.begin();
      void this.#settings.connected();
    }
    if (phase === 'error' && this.#phase !== 'error') this.#lost = ticks.now();
    this.#phase = phase;
    if (!this.#byHand.on) this.#goingOn.takeUp(state);
    // A run that ended has changed the counts and the last checks.
    const running = isActive(state.run);
    if (this.#running && !running) void this.#directory.read();
    this.#running = running;
    if (this.#listStale) this.#renewList();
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
      if (this.#byHand.forgotten(host)) void this.#giveBack();
      else this.#emit();
    } else this.#goingOn.takeUp(state);
    this.#goingOn.reconnect(state, () => !this.#orders.switching && !this.#captions.busy && this.#quiet() && !host.controller.busy, this.#health.well);
    void this.#trace();
    const limited = state.run.waitReason?.startsWith('pace_') ? state.run.retryAt : undefined;
    if (limited && limited !== this.#limited) this.#library.speedAgain();
    this.#limited = limited;
    // Also while the connection is lost, as the answer says what of the server is away.
    if (host.controller.enrolled) void this.#health.look();
    if (this.#phase === 'ready') {
      this.#captions.follow();
      void this.#library.look();
      void this.#bySchedule.look();
      // Another computer or the administrator may have changed the settings.
      if (this.#versions.look()) void this.#settings.sync();
    }
    if (this.#captionWatch.look(host, this.#running, this.#phase === 'ready')) this.#emit();
  }

  /** Something the owner should know, shown inside the window. */
  tell(words: string) {
    this.#said = words;
    this.#undo = undefined;
    this.#emit();
  }

  /** The Instagram session of this app has a login, or has none. */
  signedIn(value: boolean) {
    this.#signedIn = value;
    this.#loginSpent = false;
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
    const state = this.#state ?? this.host!.controller.state;
    const picture = (sha256: string) => this.#pictures?.named(sha256);
    const beside: Beside = {
      report: this.host?.captions?.report(),
      names: this.#own.state.names,
      picture,
      waiting: this.#library.counts?.waiting,
      today: this.#library.counts?.written_today,
    };
    const computers = captionsView(state, beside)?.computers;
    const view = viewFromState(state, {
      said: this.#said,
      unread: this.#own.state.unread,
      live: this.#photos.view(Date.now(), picture, (slot) => {
        const { name = '', seconds } = computers?.find((computer) => computer.slot === slot) ?? {};
        return { name, ...(seconds === undefined ? {} : { seconds }) };
      }),
      directory: this.#directory.profiles,
      computer: COMPUTER,
      unconnected: this.#own.state.unconnected,
      beside,
      away: this.#goingOn.away,
      settings: shown(this.#settings.values),
    });
    for (const choice of view.engine?.choices ?? []) {
      const face = choice.name && this.#pictures?.faces()[choice.name];
      if (face) choice.face = face;
      const last = choice.name ? this.#collections.last(choice.name) : undefined;
      if (last) choice.last = last;
      const kept = choice.stopped && choice.name && [state.recovery.current, ...state.recovery.saved].find((work) => work && work.profile_username === choice.name && work.disposition !== 'cancelled');
      const got = kept ? this.#collections.known(kept.campaign_id)?.reached : undefined;
      if (got?.profile === choice.name) choice.reached = { done: got.done, total: got.total };
    }
    const reached = this.#followed.now?.reached;
    if (reached) goesOnFrom(view, reached);
    // The time of the collection, and of this run since it was last added up.
    delete view.run.startedAt;
    if (this.#followed.counting !== undefined) view.run.startedAt = this.#followed.counting;
    const elapsed = this.#followed.now?.elapsed ?? 0;
    if (elapsed > 0) view.run.elapsed = elapsed;
    const { choice } = this.#library;
    const now = this.#library.choosing ?? choice?.choice;
    const running = ['working', 'waiting'].includes(view.run.state);
    const work = running || view.engine.unfinished ? this.#followed.now?.choice : undefined;
    if (choice && now)
      view.choice = {
        choice: now,
        ...(work ? { work } : {}),
        ...(work && work !== now ? { note: choiceNote(work, running, state.mode === 'all') } : {}),
        busy: this.#library.choosing !== undefined,
        line: { now: choice.choice === 'person' ? choice.person_from : choice.any_trace_from, person: choice.person_from },
        ...(this.#judged?.view(choice) ?? { examples: [], judged: { all: 0, any_trace: 0, person: 0 } }),
      };
    if (this.#schedule.view) view.schedule = this.#schedule.view;
    const { speed, speeding } = this.#library;
    if (speed) view.speed = { ...speed, speed: speeding ?? speed.speed, busy: speeding !== undefined };
    this.#inTurn.tells(view);
    const { triesAt } = this.#goingOn;
    if (view.run.state === 'waiting' && triesAt !== undefined) view.run.triesAt = triesAt;
    showHours(view, state);
    showLists(view, state);
    const { state: does, step, pause } = view.run;
    // It goes on, so it is over, or it is told as the rest of this very work.
    if (pause || (step !== undefined && !BEFORE_A_REST.includes(step))) this.#restsUntil = 0;
    if ((does === 'paused' || does === 'working') && this.#restsUntil > Date.now()) view.run.restsUntil = this.#restsUntil;
    showBegins(view, this.#asksNothing ? this.#restsUntil : 0);
    showRefusal(view, state.refused);
    showElsewhere(view, state);
    if (this.#health.view && this.host?.controller.enrolled) view.health = this.#health.view;
    if (this.#undo) view.undo = this.#undo;
    if (this.#logs) view.logs = this.#logs.view;
    if (this.#dropped) view.dropped = this.#dropped.count;
    if (this.#trial?.view) view.trial = { ...this.#trial.view };
    // A login that Instagram no longer takes is still kept here for a while.
    if (this.#signedIn !== undefined) view.signedIn = this.#signedIn && !this.#loginSpent;
    const byHand = this.#byHand.view(this.host);
    if (byHand) {
      view.engine.byHand = byHand;
      // A rest that runs on is followed by the work too.
      view.engine.afterHand = this.#afterHand(view) || !!state.run.retryAt;
    }
    if (byHand === 'open') view.engine.instagram = 'needed';
    // A page that is only read further, after a pause, is there from the start.
    view.engine.pageOpen = this.#followed.pageOpen || (view.run.profile !== undefined && state.browser.address.includes(`/${view.run.profile}/`)) || view.engine.instagram === 'needed';
    if (this.#orders.switching && view.engine) view.engine.switching = true;
    if (this.#pictures) view.faces = this.#pictures.faces();
    // Of a server that is away nobody knows what runs.
    if (this.#phase === 'ready') {
      const { contract, ...versions } = this.#versions.now;
      Object.assign(view, versions);
      const mismatch = (contract && apart(CLIENT_CONTRACT, contract)) ?? (this.#behind() ? 'server_behind' : undefined);
      if (mismatch) view.mismatch = mismatch;
    }
    const update = this.#updater?.view();
    if (update) view.update = update;
    if (this.#updater?.ended.length) view.updates = this.#updater.ended;
    const offers = this.#captions.offers(state);
    if (offers.length) view.engine.captionOffers = offers;
    // Half done, the host shows computers it has not accepted yet.
    const { held } = this.#captions;
    if (held && view.engine) view.engine.captions = { ...held, locked: true };
    byHealth(view, this.#health.well, this.#lost);
    return this.#network() ? view : withoutNetwork(view);
  }

  /** The photos of the last trial, and those that were not saved lately, which the server has
   * not. The highest score first. */
  trial(): readonly Judgement[] {
    if (!this.#trial?.photos.length) return [];
    return [...this.#trial.photos, ...(this.#dropped?.photos ?? [])].sort((a, b) => b.score - a.score);
  }

  /** The photos that were not saved lately because nobody was seen in them, those most like a
   * photo with a person first. */
  dropped(): readonly DroppedPhoto[] {
    return this.#dropped?.photos ?? [];
  }

  /** The same for the command line: where each small picture lies instead of its address. */
  droppedInFiles() {
    return { photos: (this.#dropped?.photos ?? []).map(({ src: _, file, at, ...photo }) => ({ ...photo, at: new Date(at).toISOString(), file: join(this.#dropped!.folder, file) })) };
  }

  /** `trial` for the command line: the numbers of the photos on the server instead of their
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
    // What another computer has is refused before anything here ends for it.
    const asked = this.#orders.takes(command) && this.#schedule.asks(command, this.#directory.profiles ?? [], (name) => this.#orders.stopped(name));
    const why = typeof asked === 'object' ? await asked : asked;
    if (why) return this.#refuse(why);
    const back = goesBack(command, this.#undo) ? (this.#undo.done ?? '바꾸기 전으로 되돌렸습니다.') : wayBack(command, this.#library);
    // The screen asks for this by itself, so it leaves the last answer where it is.
    if (command.type !== 'caption-refresh') {
      this.#said = this.#undo = undefined;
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
    switch (command.type) {
      case 'dismiss':
        this.#emit();
        return DONE;
      case 'files-seen':
        if (!this.#own.state.unread) return NOTHING;
        this.#own.change({ unread: undefined });
        this.#emit();
        return DONE;
      case 'update-now':
        if (!this.#updater?.view()?.now) return NOTHING;
        this.#updater.install();
        return DONE;
      case 'update-look':
        return this.#updater?.check() ? DONE : NOTHING;
      case 'enroll':
        if (command.code.length > ADDRESS) return this.#refuse(problemWords('connection_code'));
        break;
      case 'report':
        if (!(await this.#report())) return this.#refuse('점검 보고서를 만들지 못했습니다. 이 컴퓨터의 디스크에 빈 곳이 있는지 확인해 주세요.', 'failed');
        this.#said = '점검 보고서를 만들어 폴더에서 보여 드렸습니다. 파일은 이 컴퓨터에만 있습니다.';
        this.#emit();
        return DONE;
      case 'auto-resume':
        return this.#set('auto_resume', command.on);
      case 'notify':
        return this.#set('notify', command.on);
      case 'ticker':
        return this.#set('ticker', command.on);
      case 'start-minimized':
        return this.#set('start_minimized', command.on);
      case 'auto-minimize':
        return this.#set('auto_minimize', command.minutes);
      case 'log-sending': {
        const { on, level, keep_mb } = command;
        if (on !== undefined) this.#set('send_logs', on);
        if (level !== undefined) this.#set('log_level', level);
        if (keep_mb !== undefined) this.#set('log_keep_mb', keep_mb);
        return DONE;
      }
      case 'theme':
        return this.#set('theme', command.theme);
      case 'detailed-tracing':
        return this.#set('detailed_tracing', command.on);
      case 'caption-name':
        void this.#captions.name(command.address, command.name);
        return DONE;
      case 'caption-accept':
        return (await this.#captions.accept(command.address, command.model)) ?? NOTHING;
      case 'caption-decline':
        return (await this.#captions.decline(command.address)) ? DONE : NOTHING;
      case 'caption-retry': {
        const { captions } = this.host ?? {};
        if (!captions || (command.photos === null && !captions.report()?.given_up_total)) return NOTHING;
        const asked = captions.retry(command.photos);
        this.#emit();
        return asked ? DONE : NOTHING;
      }
      case 'photo-choice': {
        if (!this.#library.choice) await this.#library.begin();
        if (!this.#library.choice) return this.#unread();
        if (this.#library.choosing) return NOTHING;
        const refused = await this.#library.choose(command.choice, command.from);
        if (refused) return this.#refuse(refused);
        return this.#changed(back);
      }
      case 'speed':
      case 'day-limit':
      case 'count-anew':
      case 'hours':
      case 'free': {
        if (!this.#library.speed) await this.#library.begin();
        if (!this.#library.speed) return this.#unread();
        if (this.#library.speeding) return NOTHING;
        const refused = await changePace(this.#library, command);
        if (refused) return this.#refuse(refused);
        // The rest may end at another time now.
        this.#restsUntil = 0;
        return this.#changed(back);
      }
      case 'schedule': case 'schedule-left': {
        const { ok, words } = await this.#schedule.changes(command, this.#directory.profiles ?? []);
        if (ok) this.tell(words);
        return ok ? DONE : this.#refuse(words);
      }
      case 'change-chosen': return this.#inTurn.change(command);
      case 'photo-trial':
        if (!this.host?.controller.enrolled) {
          const { title, youCan } = TRIALS['app_not_connected']!;
          return this.#refuse(`${title}. ${youCan}`, 'not_connected');
        }
        return this.#trial?.start(command.count) ? DONE : NOTHING;
      case 'photo-trial-stop': return this.#trial?.stop() ? DONE : NOTHING;
      case 'open-instagram':
        return this.#lend(waited);
      case 'close-instagram':
        return this.#byHand.on ? this.#giveBack() : NOTHING;
      case 'pause':
      case 'stop':
      case 'cancel-wait':
        this.#byHand.stands();
        this.#own.change({ working: false });
        // Nothing runs while the server is away or before it begins. That it does not is all there is to do.
        if (waited && command.type !== 'stop' && !this.#works()) {
          this.#emit();
          return DONE;
        }
    }
    if (held) {
      this.#emit();
      return held;
    }
    if (command.type === 'collect') return this.#collects(command);
    if (command.type === 'switch-profile') return this.#orders.switchTo(command.name);
    if (command.type === 'collect-chosen') {
      const free = await this.#orders.makesWay(command);
      return free.ok ? this.#inTurn.these(command.names) : free;
    }
    if (chooses(command)) return this.#orders.choose(command);
    // Only the owner's own press says whose it is, and nothing that goes on by itself comes this way.
    if (!changesCaptions(command)) return this.#orders.run(command, command.type === 'resume' ? askedAbout(this.view()) : undefined);
    // The computers belong to the archive of the server. The two systems keep something else
    // before there is one, so this asks the connection and not them.
    if (command.type !== 'caption-check' && this.host && !this.host.controller.enrolled) {
      return this.#refuse(...UNCONNECTED);
    }
    const answer = await this.#captions.ask(command);
    // Often nothing is different afterwards, and whoever asked should know that it was done.
    if (command.type === 'caption-check' && answer.ok) {
      this.#said = '캡션 컴퓨터를 방금 다시 확인했습니다.';
      this.#emit();
    }
    return answer;
  }

  /** Without waiting for anything first, or a pause right after this would be overlooked. */
  #collects(command: Command) {
    return this.#inTurn.begin() ?? this.#orders.run(command);
  }

  /** New photos of every active profile, or the unfinished work if there is some. */
  async collectAll(ask = (command: Command) => this.command(command)) {
    const unfinished = () => Boolean(this.host && this.view().engine.unfinished);
    if (unfinished() || (await ask({ type: 'all-profiles' })).ok || unfinished()) await ask({ type: 'collect' });
  }

  /** The server has taken a setting. `back`: the way back, or what to say when this was it. */
  #changed(back: AppView['undo'] | string): CommandAnswer {
    if (typeof back === 'string') this.#said = back;
    else if (back) [this.#said, this.#undo] = [back.words, back];
    this.#emit();
    return DONE;
  }

  /** The page of Instagram for the owner. The work lets go of it first, and goes on afterwards. */
  async #lend(waited: boolean): Promise<CommandAnswer> {
    const state = this.host?.controller.state;
    if (!state) return NOTHING;
    const works = isActive(state.run) || this.#inTurn.between;
    // A rest runs on, and what follows it waits for the page.
    if (!this.#byHand.begin(works || (waited && !state.run.retryAt))) return NOTHING;
    if (!works) {
      this.#emit();
      return DONE;
    }
    const answer = this.#inTurn.decided({ type: 'pause' }) ?? (await this.#orders.run({ type: 'pause' }));
    if (!answer.ok) this.#byHand.end();
    this.#emit();
    return answer;
  }

  /** Whether the page that is given back starts the work again. */
  #afterHand({ run }: AppView) {
    return this.#byHand.resumes || run.situation === 'check_screen';
  }

  /** The page is the app's again. Work that stood still for it goes on, also after a question of Instagram. */
  async #giveBack(): Promise<CommandAnswer> {
    if (this.#orders.beginning) return NOTHING;
    // The page is kept until the work has it, or its answer would be taken for a second beginning.
    const resumes = this.#afterHand(this.view());
    if (resumes) this.#inTurn.decided({ type: 'resume' });
    const answer = resumes ? await this.#collects({ type: 'resume' }) : DONE;
    this.#byHand.end();
    this.#emit();
    return answer;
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

  /** Says why not, on the screen and to whoever asked. */
  #refuse(message: string, code: CommandAnswer['code'] = 'refused'): CommandAnswer {
    this.#said = message;
    this.#undo = undefined;
    this.#emit();
    return { ok: false, code, message };
  }

  /** The server works with this app, but is from before something that the app asks it for. */
  #behind() {
    return this.#health.behind || this.#settings.behind || this.#library.behind || this.#schedule.behind;
  }

  /** The server was asked and did not tell: it is away, or knows no such choice. */
  #unread(): CommandAnswer {
    const state = this.host?.controller.state;
    if (state?.connection.phase === 'error') return this.#refuse(cutOff(state));
    return this.#library.behind ? this.#refuse(problemWords('server_behind')) : NOTHING;
  }

  /** A wait for a limit may be over with a faster speed. The server decides that anew. */
  async #lookAgain() {
    if (this.host?.controller.state.run.waitReason !== 'pace_limit') return;
    await this.#orders.run({ type: 'cancel-wait' });
    await this.#orders.run({ type: 'resume' });
  }

  /** Opens the sign-in when the work needs it, and goes on after it or after a check. */
  #guide({ run }: AppView) {
    const controller = this.host?.controller;
    if (!controller) return;
    const needed = run.situation === 'sign_in' ? 'sign_in' : run.situation === 'check_screen' ? 'check' : undefined;
    if (isActive(controller.state.run) && !needed) this.#signIn.works(Date.now());
    if (controller.busy) return;
    const next = this.#signIn.next(needed, controller.state.browser.address);
    if (next === 'open') void controller.execute({ type: 'navigate', address: SIGN_IN });
    if (next === 'go-on') void this.#orders.run({ type: 'resume' });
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
    this.#followed.count(false);
    this.#collections.write();
    this.#listeners.clear();
  }

  #emit() {
    if (!this.host && !this.#state) return;
    const view = this.view();
    this.host?.setHandsOn(view.engine?.instagram === 'needed', this.#byHand.on && view.engine.byHand === 'open');
    for (const listener of this.#listeners) listener(view);
    // The owner says themselves when they are done with a page that they asked for.
    if (!this.#byHand.on && !this.#orders.beginning) this.#guide(view);
  }
}
