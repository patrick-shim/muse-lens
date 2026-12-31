/** The start of the app once Electron is there: first the window, then the engine, then what follows both. */
import { app, nativeTheme, net, session, shell } from 'electron';
import { join } from 'node:path';
import { host as nativeHost } from '#host';
import { browserName } from '../../host/base/browser-name';
import { CLIENT_BUILD, CLIENT_VERSION, PRODUCT_NAME } from '../../shared/release';
import type { UnreadFile } from '../../shared/view';
import { say } from '../../shared/words/say';
import { Own } from '../base/own';
import { reporter } from '../base/report';
import { hasRoom } from '../base/room';
import { type Unreadable, writeWaiting } from '../base/small-file';
import { EngineBackend } from '../collecting/engine-backend';
import { watchLogin } from '../collecting/login-watch';
import { hostInto } from '../logs/log';
import { Collections } from '../photos/collections';
import { keptPhotos } from '../photos/kept';
import { answerScreen } from '../requests/bridge';
import { Control } from '../requests/control';
import { Requests } from '../requests/requests';
import { AppSettings, SETTINGS, settingsBefore } from '../server/app-settings';
import { askThrough } from '../server/directory';
import { SCREENS, SERVER, VERSION } from '../server/server-routes';
import type { StartTimes } from '../upkeep/start-times';
import { AppWindow } from '../window/app-window';
import { createWindow, PAGE, screenSession, setApplicationMenu } from '../window/main-window';
import type { DataFolder } from './data-folder';
import { Follower } from './follower';
import { ENGINE, helpers, isAsked, program, restarted, root, startedAlone, trying } from './program';
import type { Running } from './running';
import type { Trouble } from './trouble';

const mac = process.platform === 'darwin';
const kept = (name: string) => join(app.getPath('userData'), name);

type Start = { running: Running; folder: DataFolder; trouble: Trouble; times: StartTimes };

/** What the app keeps in files of its own, and what of it could not be read. */
function openKept({ running, folder }: Start) {
  const earlier = kept('app-settings.json');
  const unread: UnreadFile[] = [];
  const unreadable = (what: 'settings' | 'work' | 'counts'): Unreadable => (instead, aside) =>
    unread.push({ name: `${what}_${instead}`, at: Date.now(), ...(aside ? { aside } : {}) });
  const own = new Own(earlier, unreadable('work'));
  running.own = own;
  // Read before this start writes to the first of them, or a new app would look like one from before.
  const before = settingsBefore(earlier, join(folder.data, 'preferences.json'));
  own.opened();
  const settings = new AppSettings(kept(SETTINGS), askThrough(ENGINE, running.enrolled, SERVER), () => before, unreadable('settings'));
  folder.central.settings = () => settings.values;
  const collections = new Collections(kept('collections.json'), unreadable('counts'));
  own.unreadable(unread);
  const resources = app.isPackaged ? join(process.resourcesPath, 'processing') : process.env['MUSELENS_RESOURCES']!;
  const photos = keptPhotos(kept, {
    engine: ENGINE,
    processor: program('processor'),
    resources,
    enrolled: running.enrolled,
    ended: (facts) => folder.log.write(['done', 'stopped', 'closed'].includes(facts.result) ? 'INFO' : 'WARN', { code: 'photo_trial_ended', ...facts }),
  });
  return { own, settings, collections, resources, photos };
}
type Kept = ReturnType<typeof openKept>;

function openWindow({ running, folder: { log } }: Start, { own, settings, photos }: Kept): AppWindow {
  const host = createWindow(screenSession(join(root, 'out', 'ui'), photos.pictureAt), join(root, 'out', 'preload.cjs'));
  // Windows ends the app without `before-quit` when somebody signs out or shuts down.
  host.on('session-end', () => {
    own.closed();
    writeWaiting();
  });
  return new AppWindow(host, {
    minutes: () => settings.values.auto_minimize,
    engine: () => running.engine,
    met: () => settings.met,
    log,
    notify: (title, body) => running.notices.notify(title, body),
    askScreens: () => askThrough(ENGINE, running.enrolled, '')(SCREENS),
    quitting: () => running.quitting,
    firstClosed: () => {
      if (own.state.toldAboutClose) return false;
      own.change({ toldAboutClose: true });
      return true;
    },
  });
}

/** Loads the page and shows the window, or leaves it where nobody is disturbed. Gives back the
 * page, which may take longer. */
async function showWindow(window: AppWindow, startMinimized: boolean, times: StartTimes) {
  // The owner pressed for the update and waits for the window. The choice is for ordinary starts.
  const away = isAsked('--hidden') || (restarted ? !isAsked('--show') && startMinimized : startMinimized || startedAlone());
  const page = window.host.loadURL(PAGE);
  await Promise.race([page, new Promise((done) => setTimeout(done, 5_000))]);
  times.done('page');
  // After an update the window is where it was before. The app works without one just as well.
  // One that was never shown is minimized without a flash. The owner may have opened it already.
  if (away) window.startAway();
  else if (restarted) window.host.showInactive();
  else window.host.show();
  return { page };
}

/** The engine with its page of Instagram. */
async function openEngine({ running, folder: { data, log, central }, trouble }: Start, { own, settings, collections, resources, photos }: Kept, window: AppWindow) {
  const { host } = window;
  const { pictures, faces, judged, dropped, trial } = photos;
  const engine = new EngineBackend({
    updater: running.updater,
    renewed: restarted,
    ask: askThrough(ENGINE, running.enrolled),
    askLibrary: askThrough(ENGINE, running.enrolled, SERVER),
    askVersion: () => askThrough(ENGINE, running.enrolled, '')(VERSION),
    pictures,
    faces,
    judged,
    dropped,
    trial,
    settings,
    logs: central,
    own,
    collections,
    openServer: (name) => window.openServer(name),
    ordered: (command) => running.requests!.command(command, 'server'),
    network: () => net.isOnline(),
    seen: () => window.visible,
    room: () => hasRoom(app.getPath('userData')),
    report: reporter(program('command'), data, (file) => shell.showItemInFolder(file), trouble.keep),
  });
  running.engine = engine;
  const remote = session.fromPartition('persist:instagram-proof-v1');
  remote.setSpellCheckerLanguages([]);
  // Before its first page, and the photos are fetched under what the page says.
  remote.setUserAgent(browserName(remote.getUserAgent()));
  const told = hostInto(log);
  const lookSignedIn = watchLogin(remote, (signedIn) => engine.signedIn(signedIn), (signedIn, why) =>
    log.write('INFO', { code: signedIn ? 'login_there' : 'login_gone', why }));
  engine.host = await nativeHost.create(
    host,
    remote,
    { helpers, resources },
    (state) => {
      told(state);
      engine.publish(state);
    },
    {
      ...engine.live,
      trace: (frame, by) => {
        const job = frame.context.job_id;
        if (job !== undefined) log.job = String(job);
        central.trace(frame, by);
      },
      panicked: central.panicked,
      chosen: () => settings.values,
    },
    (jpeg) => void (host.isDestroyed() || host.webContents.send('muselens:page', jpeg)),
  );
  return { engine, lookSignedIn };
}

/** What the owner should know of this start. */
function tellOfStart({ running, folder: { hadData, log } }: Start, engine: EngineBackend, own: Own, window: AppWindow) {
  if (isAsked('--updated')) engine.tell(say('The app was changed to version {version}.', { version: CLIENT_VERSION }));
  const returned = isAsked('--not-updated') && running.updater?.returned();
  if (returned) engine.tell(returned);
  else if (own.cutOff) {
    log.write('WARN', { code: 'app_was_cut_off', working: own.state.working });
    if (own.state.working) engine.tell(say('The app closed suddenly. The collected photos are safe, and collecting continues by itself.'));
  }
  if (!hadData && !window.visible)
    running.notices.notify(
      say('{product} is on', { product: PRODUCT_NAME }),
      mac
        ? say('Click its icon in the Dock or the menu bar to open the window.')
        : say('Click its icon on the taskbar or in the notification area to open the window.'),
    );
}

/** The command line reaches the app. */
async function openControl({ running, folder, trouble }: Start, engine: EngineBackend, requests: Requests, window: AppWindow) {
  running.control = new Control({
    folder: folder.operations,
    version: CLIENT_VERSION,
    requests,
    view: () => engine.view(),
    trial: (from) => engine.review.trialInNumbers(from),
    dropped: () => engine.review.droppedInFiles(),
    machine: () => window.machineOnce(),
    computers: () => engine.computers(),
    faces: () => engine.faces(),
    subscribe: (listener) => engine.subscribe(listener),
    open: running.open,
    window: () => window.state,
    putAway: () => window.putAway(),
    quit: () => app.quit(),
  });
  // Without it the app works as ever, only the command line does not reach it.
  await running.control.start().catch((error: unknown) => trouble.keep(error, 'control_unavailable'));
}

export async function start(given: Start) {
  const { running, folder, trouble, times } = given;
  const { data, log, central } = folder;
  times.done('electron');
  const keeps = openKept(given);
  const { own, settings } = keeps;
  nativeTheme.themeSource = settings.values.theme;
  const window = openWindow(given, keeps);
  running.window = window;
  times.done('window');
  // Until then the screen says that the app is getting ready.
  let nowReady = () => {};
  const ready = new Promise<void>((done) => (nowReady = done));
  answerScreen(window.host, { engine: () => running.engine, requests: () => running.requests, ready });

  // The window comes first, so nothing that is slow or asks for something leaves the owner
  // without one.
  // Before its first server there are only the first steps, and the owner needs the window for them.
  const { page } = await showWindow(window, settings.values.start_minimized && settings.met, times);
  window.measure(ENGINE, app.getPath('userData'), (error) => trouble.keep(error, 'machine_unavailable'));
  const { engine, lookSignedIn } = await openEngine(given, keeps, window);
  const requests = new Requests(engine, log);
  running.requests = requests;
  central.start(askThrough(ENGINE, running.enrolled, SERVER));
  if (trying) running.updater?.start(trying, trying);
  else running.updater?.start();
  lookSignedIn();
  const menu = () => setApplicationMenu(() => running.open('settings'));
  const follower = new Follower({ engine, window, notices: running.notices, own, log, data, act: running.act, menu });
  running.follower = follower;

  menu();
  await page;
  times.done('engine');
  nowReady();
  tellOfStart(given, engine, own, window);
  follower.alarm(kept('alarms.json'));
  window.seen();
  await openControl(given, engine, requests, window);
  log.write('INFO', { code: 'app_started', version: CLIENT_VERSION, build: CLIENT_BUILD, ...times.fields });
}
