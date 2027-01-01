// What the screens, the tray and the command line are shown: the state of the host, and what
// every part of the app knows beside it. It only reads.
import type { HostState, Host } from '../../host/base/types';
import { computersView } from '../../shared/computers';
import { choiceNote } from '../../shared/presentation';
import { CLIENT_CONTRACT } from '../../shared/release';
import type { AppView } from '../../shared/view';
import type { Own } from '../base/own';
import type { CaptionChanges } from '../captions/caption-changes';
import { captionsView, type Beside } from '../captions/captions';
import type { Collections } from '../photos/collections';
import type { Dropped } from '../photos/dropped';
import type { Judged } from '../photos/judged';
import type { PhotoTrial } from '../photos/photo-trial';
import type { PhotoFeed } from '../photos/photos';
import type { Pictures } from '../photos/pictures';
import { shown, type AppSettings } from '../server/app-settings';
import type { Computers } from '../server/computers';
import type { Directory } from '../server/directory';
import type { Faces } from '../photos/faces';
import type { Health } from '../server/health';
import type { Library } from '../server/library';
import { apart, type ServerVersions } from '../server/versions';
import type { Updater } from '../upkeep/updater';
import type { ByHand } from './by-hand';
import { byHealth, goesOnFrom, viewFromState } from './engine-view';
import type { Followed } from './followed';
import type { GoingOn } from './going-on';
import type { ByRota } from './by-rota';
import type { InTurn } from './in-turn';
import type { Login } from './login';
import { withoutNetwork } from './no-network';
import type { Orders } from './orders';
import { awayOf } from './outage';
import type { OwnersPage } from './owners-page';
import type { Parts } from './parts';
import { showElsewhere, showHours, showLists, showRefusal } from './refusal';
import type { Rest } from './rest';
import type { Said } from './said';
import type { Schedule } from './schedule';

/** What is read for the view. All of it is made once, with the backend. */
export type Known = {
  /** A first suggestion for the name on the server. */
  computer: string;
  said: Said;
  own: Own;
  settings: AppSettings;
  library: Library;
  directory: Directory;
  schedule: Schedule;
  health: Health;
  computers: Computers;
  versions: ServerVersions;
  /** The server is from before something that the app asks it for. */
  behind: () => boolean;
  photos: PhotoFeed;
  collections: Collections;
  followed: Followed;
  goingOn: GoingOn;
  orders: Orders;
  inTurn: InTurn;
  rota: ByRota;
  rest: Rest;
  login: Login;
  byHand: ByHand;
  page: OwnersPage;
  captions: CaptionChanges;
  network: () => boolean;
  pictures: Pictures | undefined;
  faces: Faces;
  judged: Judged | undefined;
  dropped: Dropped | undefined;
  trial: PhotoTrial | undefined;
  updater: Updater | undefined;
  logs: Parts['logs'];
};

/** `connected`: whether the last news of the host was a good connection. `lost`: when it last found the server away. */
export type Moment = { state: HostState; host: Host | undefined; connected: boolean; lost: number };

export function wholeView(known: Known, now: Moment): AppView {
  const { state, host, connected, lost } = now;
  const view = begun(known, now);
  view.faces = known.faces.over(known.pictures?.faces());
  showChoices(view, state, known);
  showCollection(view, state, known);
  showLibrary(view, state, known);
  showWork(view, state, known);
  if (known.health.view && host?.controller.enrolled) view.health = known.health.view;
  showBeside(view, known);
  showPage(view, state, host, known);
  if (known.orders.switching) view.engine.switching = true;
  // Of a server that is away nobody knows what runs.
  if (connected) showVersions(view, known);
  showCaptions(view, state, known);
  byHealth(view, known.health.well, lost);
  const computers = known.computers.view;
  if (computers && host?.controller.enrolled) view.computers = computersView(computers, view.run, view.faces);
  return known.network() ? view : withoutNetwork(view);
}

/** The state of the host, with the photos on their way and the caption computers. */
function begun({ said, own, settings, library, directory, photos, goingOn, pictures, computer }: Known, { state, host }: Moment) {
  const picture = (sha256: string) => pictures?.named(sha256);
  const beside: Beside = {
    report: host?.captions?.report(),
    names: own.state.names,
    picture,
    waiting: library.counts?.waiting,
    today: library.counts?.written_today,
  };
  const computers = captionsView(state, beside)?.computers;
  return viewFromState(state, {
    said: said.words,
    unread: own.state.unread,
    live: photos.view(Date.now(), picture, (slot) => {
      const { name = '', seconds } = computers?.find((one) => one.slot === slot) ?? {};
      return { name, ...(seconds === undefined ? {} : { seconds }) };
    }),
    directory: directory.profiles,
    computer: own.state.called ?? computer,
    unconnected: own.state.unconnected,
    left: own.state.left,
    beside,
    away: goingOn.away,
    settings: shown(settings.values),
  });
}

/** Of each profile its face, its last collection and how far stopped work got. */
function showChoices(view: AppView, { recovery }: HostState, { collections }: Known) {
  for (const choice of view.engine.choices ?? []) {
    const face = choice.name && view.faces?.[choice.name];
    if (face) choice.face = face;
    const last = choice.name ? collections.last(choice.name) : undefined;
    if (last) choice.last = last;
    const kept = choice.stopped && choice.name && [recovery.current, ...recovery.saved].find((work) => work && work.profile_username === choice.name && work.disposition !== 'cancelled');
    const got = kept ? collections.known(kept.campaign_id)?.reached : undefined;
    if (got?.profile === choice.name) choice.reached = { done: got.done, total: got.total };
  }
}

/** How far the collection is, its time, and that of this run since it was last added up. */
function showCollection(view: AppView, { run }: HostState, { followed }: Known) {
  view.saved = followed.saved(run);
  const reached = followed.now?.reached;
  if (reached) goesOnFrom(view, reached);
  delete view.run.startedAt;
  if (followed.counting !== undefined) view.run.startedAt = followed.counting;
  const elapsed = followed.now?.elapsed ?? 0;
  if (elapsed > 0) view.run.elapsed = elapsed;
}

/** What the server keeps for all computers: which photos, when and how fast. */
function showLibrary(view: AppView, { mode }: HostState, { library, judged, followed, schedule, own: { state: { paused } } }: Known) {
  const { choice, choosing, speed, speeding } = library;
  const now = choosing ?? choice?.choice;
  const running = ['working', 'waiting'].includes(view.run.state);
  const work = running || view.engine.unfinished ? followed.now?.choice : undefined;
  if (choice && now)
    view.choice = {
      choice: now,
      ...(work ? { work } : {}),
      ...(work && work !== now ? { note: choiceNote(work, running, mode === 'all') } : {}),
      busy: choosing !== undefined,
      line: { now: choice.choice === 'person' ? choice.person_from : choice.any_trace_from, person: choice.person_from },
      ...(judged?.view(choice) ?? { examples: [], judged: { all: 0, any_trace: 0, person: 0 } }),
    };
  if (schedule.view) view.schedule = { ...schedule.view, ...(paused ? { paused } : {}) };
  if (speed) view.speed = { ...speed, speed: speeding ?? speed.speed, busy: speeding !== undefined };
}

/** What comes next, how long it waits and why. The later ones read what the earlier ones wrote. */
function showWork(view: AppView, state: HostState, { inTurn, rota, goingOn, rest, own }: Known) {
  // It only waited for something that was away, and then its owner paused it.
  if (own.state.paused && view.run.state === 'needs_you' && view.engine.unfinished?.canResume && awayOf(state.run)) {
    view.run.state = 'paused';
    delete view.run.situation;
  }
  inTurn.tells(view);
  rota.tells(view);
  const { triesAt, closed } = goingOn;
  if (view.run.state === 'paused' && closed) view.run.closed = true;
  if (view.run.state === 'waiting' && triesAt !== undefined) view.run.triesAt = triesAt;
  showHours(view, state);
  showLists(view, state);
  rest.tells(view);
  showRefusal(view, state.refused);
  showElsewhere(view, state);
}

function showBeside(view: AppView, { said, logs, dropped, trial, login, updater }: Known) {
  if (said.undo) view.undo = said.undo;
  if (logs) view.logs = logs.view;
  if (dropped) view.dropped = dropped.count;
  if (trial?.view) view.trial = { ...trial.view };
  if (login.counts !== undefined) view.signedIn = login.counts;
  const update = updater?.view();
  if (update) view.update = update;
  if (updater?.ended.length) view.updates = updater.ended;
}

/** Whose the page of Instagram is, and whether it is there. */
function showPage(view: AppView, { run, browser }: HostState, host: Host | undefined, { byHand, page, followed }: Known) {
  const lent = byHand.view(host);
  if (lent) {
    view.engine.byHand = lent;
    // A rest that runs on is followed by the work too.
    view.engine.afterHand = page.startsWork(view) || !!run.retryAt;
  }
  if (lent === 'open') view.engine.instagram = 'needed';
  // A page that is only read further, after a pause, is there from the start.
  view.engine.pageOpen = followed.pageOpen || (view.run.profile !== undefined && browser.address.includes(`/${view.run.profile}/`)) || view.engine.instagram === 'needed';
}

function showVersions(view: AppView, { versions, behind }: Known) {
  const { contract, can, ...found } = versions.now;
  Object.assign(view, found);
  if (can?.length) view.serverCan = can;
  const mismatch = (contract && apart(CLIENT_CONTRACT, contract)) ?? (behind() ? 'server_behind' : undefined);
  if (mismatch) view.mismatch = mismatch;
}

function showCaptions(view: AppView, state: HostState, { captions }: Known) {
  const offers = captions.offers(state);
  if (offers.length) view.engine.captionOffers = offers;
  // Half done, the host shows computers it has not accepted yet.
  if (captions.held) view.engine.captions = { ...captions.held, locked: true };
}
