import { app, BrowserWindow, dialog, nativeTheme, net, Notification, powerMonitor, powerSaveBlocker, protocol, safeStorage, session, shell } from 'electron';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { format } from 'node:util';
import { keepsAwake, longRunEnded, progressShare, type MenuAction } from '../shared/presentation';
import { CLIENT_BUILD, PRODUCT_NAME, CLIENT_VERSION } from '../shared/release';
import type { AppView, Screen } from '../shared/view';
import { host as nativeHost } from '#host';
import { browserName } from '../host/base/browser-name';
import { isActive } from '../host/base/run-presentation';
import { Alarms } from './window/alarms';
import { answerScreen } from './requests/bridge';
import { Control } from './requests/control';
import { copyBefore, finishPutBack, forgetCopies, updateIsOpen } from './upkeep/data-copy';
import { askThrough } from './server/directory';
import { SERVER, VERSION } from './server/server-routes';
import { Collections } from './photos/collections';
import { EngineBackend } from './collecting/engine-backend';
import { appFolder, folderNews, forgetFormer, moveLater, type AppFolder } from './upkeep/former';
import { FORMER_KEY_OWNER, formerApp } from './upkeep/former-app';
import { hostInto, Log, runInto } from './logs/log';
import { CentralLog } from './logs/central';
import { hasLockedLogin, takeLoginAlong } from './upkeep/login-copy';
import { watchLogin } from './collecting/login-watch';
import { Dropped } from './photos/dropped';
import { Judged } from './photos/judged';
import { PhotoTrial } from './photos/photo-trial';
import { Presence } from './window/presence';
import { AppSettings, settingsBefore } from './server/app-settings';
import { Own } from './base/own';
import { Pictures } from './photos/pictures';
import { hasRoom } from './base/room';
import { createWindow, PAGE, screenSession, setApplicationMenu } from './window/main-window';
import { Machine } from './base/machine';
import { Requests } from './requests/requests';
import { ScreenAgain } from './window/screen-again';
import { writeWaiting, type Unreadable } from './base/small-file';
import { runsSilently } from './upkeep/second-start';
import { checkFolder, StartRefused } from './upkeep/start-refused';
import { StartTimes } from './upkeep/start-times';
import { TrayIcon } from './window/tray';
import { reporter } from './base/report';
import { Updater } from './upkeep/updater';
import type { UnreadFile } from '../shared/view';

/** Where Chromium keeps the login, in its own folder. */
const LOGIN = join('Partitions', 'instagram-proof-v1');
const times = new StartTimes(process.getCreationTime());
times.done('program');
const root = app.getAppPath();
const manifest = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')) as {
  version: string;
};
const helpers = app.isPackaged
  ? process.platform === 'darwin'
    ? join(dirname(process.resourcesPath), 'Helpers')
    : join(process.resourcesPath, 'helpers')
  : (process.env['MUSELENS_HELPERS'] ?? '');

const ENGINE = join(helpers, nativeHost.program('engine'));

/** How long the owner has to be away from the computer to count as gone. */
const AWAY_SECONDS = 5 * 60;
/** Only the tests set it: a copy that is not installed looks for updates this often. */
const trying = app.isPackaged ? 0 : Number(process.env['MUSELENS_UPDATES'] ?? 0);

/** Its folder is known only after the data was found. */
let log: Log | undefined;
let central: CentralLog | undefined;
let engine: EngineBackend | undefined;
let own: Own | undefined;
/** Keeps what went wrong in the log. */
function keepError(error: unknown, code = 'error') {
  const text = format(error);
  process.stderr.write(`${text}\n`);
  log?.write('ERROR', { code, version: CLIENT_VERSION, build: CLIENT_BUILD, message: text.slice(0, 4_000) });
}
// Nobody sees the output of an installed app, so every part of it that reports an error is kept.
console.error = (...what: unknown[]) => keepError(format(...what));
// Electron would open a window for it that stops the whole process, and with it the work. A
// second start of the app then finds no answer and ends this one.
process.on('uncaughtException', (error) => {
  keepError(error);
  engine?.tell('문제가 생겼지만 계속 일하고 있습니다. 자세한 내용은 기록 파일에 남겼습니다.');
});
process.on('unhandledRejection', (error) => keepError(error));

const RESTARTED = ['--updated', '--not-updated', '--moved'];
let failed = false;
/**
 * A copy that tests or a developer run beside the installed app has no icon in the Dock, the menu
 * bar or beside the clock, where it would be taken for that one. Tests on Linux have a screen of their own.
 */
const hasIcons = app.isPackaged || process.platform === 'linux' || process.env.MUSELENS_TESTS_MAY_SHOW === '1';
/** The system, an update or the command line started the app, and not the owner. */
const startedAlone = () =>
  ['--hidden', ...RESTARTED].some((flag) => process.argv.includes(flag)) || (process.platform === 'darwin' && app.getLoginItemSettings().wasOpenedAtLogin);
/** Nothing was changed, and the owner is told so. */
function cannotStart(error: unknown, why = '') {
  keepError(error, 'cannot_start');
  // The message waits for the owner, so another start of the app must not wait for this one.
  app.releaseSingleInstanceLock();
  failed = true;
  const [title, body] = [`${PRODUCT_NAME} 앱을 시작하지 못했습니다`, `${why}사진, 로그인, 이어서 할 작업은 그대로 있습니다.`];
  if (!app.isPackaged) return app.exit(1);
  if (!startedAlone()) {
    dialog.showErrorBox(title, body);
    return app.exit(1);
  }
  // Nobody is at the app, so nothing comes before what the owner does now.
  void app.whenReady().then(async () => {
    const last = new Notification({ title, body });
    last.show();
    await new Promise((done) => setTimeout(done, 5_000));
    app.exit(1);
  });
}

app.setName(PRODUCT_NAME);
app.setAboutPanelOptions({ applicationName: PRODUCT_NAME, applicationVersion: CLIENT_VERSION, version: String(CLIENT_BUILD) });
let data = '';
/** The private folder for what the app itself keeps. */
let operations = '';
let hadData = false;
/** What became of the folder under the name of the earlier app. Nothing in a test. */
let folder: AppFolder | undefined;
/** The login still needs the key that macOS keeps for the earlier app. */
let locked = false;
try {
  const wanted = app.isPackaged ? undefined : process.env['MUSELENS_DATA'];
  // It would be the folder of the app that is installed here. Only `tests/moving.mjs` and `moving-windows.mjs` do this, in a home of their own.
  if (!app.isPackaged && !wanted && !process.env['MUSELENS_TRIES_MOVING']) throw new Error('A copy that is not installed needs MUSELENS_DATA');
  checkFolder(ENGINE, wanted);
  folder = wanted === undefined ? appFolder(ENGINE, (former) => copyBefore(manifest.version, former, true)) : undefined;
  data = wanted ?? folder!.data;
  finishPutBack(data);
  hadData = existsSync(data);
  const folders = nativeHost.prepare(helpers, data, !app.isPackaged);
  operations = folders.operations;
  log = new Log(join(operations, 'logs'));
  central = new CentralLog(join(operations, 'logs'), CLIENT_VERSION);
  log.also = central.own;
  log.elsewhere = central.has;
  for (const [from, to] of folder?.moved ?? []) log.write('INFO', { code: 'folder_moved', from, to });
  if (folder?.state)
    log.write(['moved', 'update', 'running'].includes(folder.state) ? 'INFO' : 'WARN', { code: 'folder', state: folder.state, folder: data, why: folder.why });
  // The key has the name of the app that made it.
  locked = process.platform === 'darwin' && hasLockedLogin(join(folders.userData, LOGIN));
  if (locked) app.setName(FORMER_KEY_OWNER);
  app.setPath('userData', folders.userData);
  app.setPath('sessionData', folders.userData);
  app.setPath('crashDumps', join(folders.operations, 'crashes'));
  app.setAppLogsPath(join(folders.operations, 'logs'));
} catch (error: unknown) {
  cannotStart(error, error instanceof StartRefused ? error.why : '');
}
if (process.platform === 'win32')
  app.setAppUserModelId('kr.co.neostation.MuseLens');
protocol.registerSchemesAsPrivileged([
  { scheme: 'app', privileges: { standard: true, secure: true } },
]);
let window: BrowserWindow | undefined;
let presence: Presence | undefined;
let screenAgain: ScreenAgain | undefined;
let requests: Requests | undefined;
let control: Control | undefined;
let quitTask: Promise<void> | undefined;
let tray: TrayIcon | undefined;
let awake: number | undefined;
let quitting = false;
let machine: Machine | undefined;
/** What the owner has to do is told by it alone. */
let alarms: Alarms | undefined;
/** How often it looks when nothing changes, as some things are told only once they last. */
const ALARMS_LOOK = 30_000;
/** A notification is kept until it is gone, or the system may drop its click. */
let shown: Notification | undefined;

function open(screen?: Screen) {
  if (!window || window.isDestroyed()) return;
  presence?.open();
  screenAgain?.opened();
  if (screen) window.webContents.send('muselens:screen', screen);
}

/** It never brings the window up. Only a click on it does. */
function notify(title: string, body: string, screen: Screen = 'collect', cause?: string) {
  log?.write('INFO', { code: 'notified', title, cause });
  // For a notification Electron puts a shortcut into the Start menu of Windows and itself into
  // the registry, in the name of the app. A copy that is not installed leaves the computer as it was.
  if (!app.isPackaged || !Notification.isSupported()) return;
  shown = new Notification({ title, body });
  shown.on('click', () => open(screen));
  shown.show();
}

const work = () => {
  const run = engine?.host?.controller.state.run;
  return run && isActive(run) ? 'run' : 'none';
};
/** Also in another program: the window closes and comes back. A trial of the line waits for
 * the owner, and would be lost. */
const inUse = () => powerMonitor.getSystemIdleTime() < AWAY_SECONDS || engine?.view().trial?.state === 'looking' || engine?.view().engine.byHand !== undefined;
const visible = () => !!presence?.visible;

function createUpdater() {
  const windows = process.platform === 'win32';
  const controller = () => engine?.host?.controller;
  return new Updater({
    engine: ENGINE,
    app: windows ? dirname(process.execPath) : dirname(dirname(process.resourcesPath)),
    data,
    build: CLIENT_BUILD,
    enrolled: () => controller()?.enrolled ?? null,
    work,
    makeWay: () => controller()?.makeWay(),
    inUse,
    visible,
    asks: (version) => notify(`새 버전 ${version}이 있습니다`, '이번 버전은 직접 누르셔야 바뀝니다. 설정의 업데이트를 열어 주세요.', 'settings'),
    gaveUp: (version, why) => notify(`새 버전 ${version}으로 바꾸지 못했습니다`, `${why} 지금 버전은 그대로 잘 동작합니다.`, 'settings'),
    log: (level, fields) => log?.write(level, fields),
    quit: () => app.quit(),
    changed: () => engine?.changed(),
  });
}

times.done('folder');
// From here on things happen while the lines below are still to come, and in the built program a
// line that has not come yet is only `undefined`. So nothing here is used above its own line,
// which `npm run check` sees to.
let updater: Updater | undefined;
if (failed) log?.write('WARN', { code: 'not_started', version: CLIENT_VERSION });
else if (await runsSilently(operations)) {
  log?.write('WARN', { code: 'second_start_refused', version: CLIENT_VERSION, build: CLIENT_BUILD });
  if (app.isPackaged && !process.argv.includes('--hidden'))
    dialog.showErrorBox(
      `${PRODUCT_NAME} 앱이 이미 켜져 있습니다`,
      '켜져 있는 앱이 바빠서 아직 대답하지 않습니다. 하던 일을 끊지 않으려고 새로 열지 않았습니다. 잠시 뒤 다시 열어 주세요.',
    );
  app.exit(1);
} else if (!app.requestSingleInstanceLock()) {
  // The app that runs already was told and shows itself.
  log?.write('INFO', { code: 'already_running', version: CLIENT_VERSION });
  app.exit(0);
} else {
  // Beside somebody who uses this Mac a test neither comes to the front nor into the Dock.
  if (!hasIcons) app.setActivationPolicy?.('accessory');
  if (app.isPackaged || trying) {
    updater = createUpdater();
    updater.begin();
  }
  // Before Chromium opens the login, and only while no other copy of the app runs.
  try {
    copyBefore(manifest.version, data, hadData);
  } catch (error: unknown) {
    const full = (error as NodeJS.ErrnoException).code === 'ENOSPC';
    cannotStart(
      error,
      `이전 버전으로 돌아갈 때 쓸 복사본을 만들지 못했습니다. ${full ? '디스크 공간을 비우고' : '잠시 뒤'} 다시 열어 주세요. `,
    );
  }
}

times.done('alone');

function act(action: MenuAction) {
  if (action === 'open') open();
  else if (action === 'settings') open('settings');
  else if (action === 'quit') app.quit();
  else {
    // Collecting from the menu means every active profile.
    if (action === 'collect') void engine?.collectAll((command) => requests!.command(command, 'menu'));
    else void requests?.command({ type: action }, 'menu');
  }
}

/** Other windows hide ours all over. macOS tells it, and on Windows the engine looks. */
let covered = false;
function seen() {
  if (!window || window.isDestroyed()) return;
  if (!window.webContents.isCrashed()) window.webContents.send('muselens:seen', visible() && !covered);
  // Windows is asked whether it is still covered by the engine that measures.
  const watched = visible() && (process.platform === 'win32' || !covered);
  machine?.watch(watched && !!engine?.host && engine.view().settings.ticker);
}

/** The server may have changed it just before the app was closed, so it is compared with what the system was told. */
function startsWithComputer(atLogin: boolean) {
  if (!app.isPackaged || !own || own.state.atLogin === atLogin) return;
  app.setLoginItemSettings({ openAtLogin: atLogin, args: ['--hidden'] });
  own.change({ atLogin });
}

function follow(before: AppView, view: AppView) {
  if (window && !window.isDestroyed()) {
    if (!window.webContents.isCrashed()) window.webContents.send('muselens:changed', view);
    const share = progressShare(view.run);
    window.setProgressBar(share, {
      mode: share === 2 ? 'indeterminate' : view.run.state === 'working' ? 'normal' : 'paused',
    });
  }
  tray?.update(view);
  nativeTheme.themeSource = view.settings.theme;
  if (keepsAwake(view) && awake === undefined) awake = powerSaveBlocker.start('prevent-app-suspension');
  else if (!keepsAwake(view) && awake !== undefined) {
    powerSaveBlocker.stop(awake);
    awake = undefined;
  }
  if (before.settings.ticker !== view.settings.ticker) seen();
  if (before.settings.autoMinimize !== view.settings.autoMinimize || before.engine.instagram !== view.engine.instagram) presence?.look();
  startsWithComputer(view.settings.autoResume);
  alarms?.look(view);
  const ended = longRunEnded(before, view);
  if (ended) notify(ended.title, ended.body);
}

/** macOS gave no key for the login of the earlier version. True goes on without it. */
const withoutLogin = async () => {
  if (!visible()) {
    notify('인스타그램 로그인을 옮기지 못했습니다', '앱을 열면 어떻게 할지 고를 수 있습니다.');
    await presence!.opened();
  }
  const { response } = await dialog.showMessageBox(window!, {
    type: 'question',
    message: '인스타그램 로그인을 옮기지 못했습니다',
    detail:
      '이전 버전의 로그인을 옮기려면 Mac의 로그인 암호가 한 번 필요합니다. 다시 열어 암호를 넣으면 로그인이 그대로 이어지고, 다음부터는 묻지 않습니다.',
    buttons: ['다시 열기', '새로 로그인하기'],
    defaultId: 0,
    cancelId: 0,
  });
  return response === 1;
};

/**
 * While macOS asks for the password this process stands still, and Chromium may begin its
 * network process again. A request from that moment is never answered. So nothing is asked
 * of the session until it has answered once, and after ten seconds the app goes on anyway.
 */
async function answers(remote: Electron.Session) {
  for (let attempt = 0; attempt < 10; attempt++) {
    const asked = remote.cookies.get({ name: 'sessionid' }).then(() => true, () => true);
    if (await Promise.race([asked, new Promise<false>((done) => setTimeout(() => done(false), 1_000))])) return;
  }
  console.error('The session of Instagram does not answer');
}

/** The former folder moves when it may, and what else had the former name goes once this version works. */
function leaveFormer(folder: AppFolder) {
  const news = folderNews(folder);
  if (news) engine!.tell(news);
  moveLater(
    ENGINE,
    folder,
    () => !quitting && !quitTask && !inUse() && work() === 'none',
    () => {
      log?.write('INFO', { code: 'folder_moves_now' });
      const before = process.argv.slice(1).filter((word) => ![...RESTARTED, '--hidden'].includes(word));
      app.relaunch({ args: [...before, visible() ? '--moved' : '--hidden'] });
      app.quit();
    },
    trying || undefined,
  );
  let done = false;
  return (view: AppView) => {
    if (done || view.engine.connection !== 'connected' || view.signedIn === undefined) return;
    done = true;
    void forgetFormer(ENGINE, view.signedIn && !locked).then((gone) => {
      for (const what of gone) log?.write('INFO', { code: 'former_removed', what });
      // On Windows the entry has the name of the app.
      // On macOS it belongs to the bundle ID, which changed in 0.00.14.
      if ((process.platform === 'win32' || gone.some((what) => what.includes('/Library/'))) && app.isPackaged && view.settings.autoResume) app.setLoginItemSettings({ openAtLogin: true, args: ['--hidden'] });
    });
  };
}

/** Each copy of the data is as large as the data, so one is enough once this version works. */
function leaveCopies() {
  let done = false;
  return (view: AppView) => {
    if (done || view.engine.connection !== 'connected' || updateIsOpen(data)) return;
    done = true;
    forgetCopies(manifest.version, data).then(
      (gone) => gone.length && log?.write('INFO', { code: 'copies_removed', what: gone.join(', ') }),
      console.error,
    );
  };
}

/** Into the trash, so the owner can take it back. */
async function removeFormerApp() {
  try {
    const former = formerApp(dirname(dirname(process.resourcesPath)), (bundle) =>
      execFileSync('/usr/bin/plutil', ['-extract', 'CFBundleIdentifier', 'raw', '-o', '-', join(bundle, 'Contents', 'Info.plist')], {
        encoding: 'utf8',
      }).trim(),
    );
    if (!former) return;
    const name = basename(former, '.app');
    await shell.trashItem(former).then(
      () => engine?.tell(`이제 ${PRODUCT_NAME} 앱만 쓰면 됩니다. 이전 이름의 ${name} 앱은 휴지통으로 옮겼습니다.`),
      () => notify(`이전 이름의 ${name} 앱을 지워 주세요`, '응용 프로그램 폴더에서 휴지통으로 옮기면 됩니다. 로그인과 사진은 그대로 있습니다.'),
    );
  } catch (error: unknown) {
    console.error(error);
  }
}

/** The photos that the screens show, each kind in its folder. */
function keptPhotos(kept: (name: string) => string, enrolled: () => string | null, resources: string) {
  const pictures = new Pictures(kept('recent-photos'));
  const judged = new Judged(kept('judged-photos'));
  const dropped = new Dropped(kept('dropped-photos'));
  const trial = new PhotoTrial({
    engine: ENGINE,
    processor: join(helpers, nativeHost.program('processor')),
    resources,
    folder: kept('photo-trial'),
    enrolled,
    ended: (facts) => log?.write(['done', 'stopped', 'closed'].includes(facts.result) ? 'INFO' : 'WARN', { code: 'photo_trial_ended', ...facts }),
  });
  const pictureAt = (address: string) => pictures.read(address) ?? judged.read(address) ?? dropped.read(address) ?? trial.read(address);
  return { pictures, judged, dropped, trial, pictureAt };
}

async function start() {
  times.done('electron');
  const kept = (name: string) => join(app.getPath('userData'), name);
  const enrolled = () => engine?.host?.controller.enrolled ?? null;
  const earlier = kept('app-settings.json');
  const unread: UnreadFile[] = [];
  const unreadable = (what: 'settings' | 'work' | 'counts'): Unreadable => (instead, aside) =>
    unread.push({ name: `${what}_${instead}`, at: Date.now(), ...(aside ? { aside } : {}) });
  own = new Own(earlier, unreadable('work'));
  own.opened();
  const settings = new AppSettings(kept('settings.json'), askThrough(ENGINE, enrolled, SERVER), () => settingsBefore(earlier, join(data, 'preferences.json')), unreadable('settings'));
  central!.settings = () => settings.values;
  const collections = new Collections(kept('collections.json'), unreadable('counts'));
  own.unreadable(unread);
  nativeTheme.themeSource = settings.values.theme;
  const resources = app.isPackaged ? join(process.resourcesPath, 'processing') : process.env['MUSELENS_RESOURCES']!;
  const { pictures, judged, dropped, trial, pictureAt } = keptPhotos(kept, enrolled, resources);
  const mac = process.platform === 'darwin';
  window = createWindow(screenSession(join(root, 'out', 'ui'), pictureAt), join(root, 'out', 'preload.cjs'));
  // Windows ends the app without `before-quit` when somebody signs out or shuts down.
  window.on('session-end', () => {
    own?.closed();
    writeWaiting();
  });
  times.done('window');
  const host = window;
  presence = new Presence(host, {
    platform: process.platform,
    minutes: () => settings.values.auto_minimize,
    signingIn: () => engine?.view().engine.instagram === 'needed',
    putAway: (why) => log?.write('INFO', { code: 'window_put_away', why }),
  });
  screenAgain = new ScreenAgain({
    load: () => host.loadURL(PAGE),
    cover: () => void engine?.host?.setViewport({ x: 0, y: 0, width: 1, height: 1, visible: false }),
    ended: ({ reason, exitCode }, again) =>
      log?.write('ERROR', { code: 'screen_ended', reason, exit_code: exitCode, opens_again: again, version: CLIENT_VERSION, build: CLIENT_BUILD }),
    back: () => {
      log?.write('INFO', { code: 'screen_back' });
      engine?.tell('화면에 문제가 생겨 다시 열었습니다. 하던 일은 멈추지 않았습니다.');
    },
    givesUp: () =>
      notify(`${PRODUCT_NAME} 화면이 자꾸 꺼집니다`, '하던 일은 계속하고 있습니다. 화면을 다시 열려면 이 알림을 누르세요.'),
  });
  host.webContents.on('render-process-gone', (_event, gone) => {
    if (!quitting) screenAgain?.gone(gone);
  });
  // Until then the screen says that the app is getting ready.
  let nowReady = () => {};
  const ready = new Promise<void>((done) => (nowReady = done));
  answerScreen(host, { engine: () => engine, requests: () => requests, ready });

  const presented = () => engine?.host?.presentation();
  for (const name of ['minimize', 'restore', 'maximize', 'unmaximize', 'hide', 'show', 'focus', 'blur', 'resize'] as const)
    host.on(name as 'show', presented);
  for (const name of ['minimize', 'restore', 'hide', 'show', 'focus'] as const)
    host.on(name as 'show', () => {
      // On macOS `hide` comes for a covered window, too, which still calls itself visible.
      covered = process.platform === 'darwin' && (name === 'hide' || name === 'minimize');
      seen();
    });

  host.on('close', (event) => {
    if (quitting) return;
    event.preventDefault();
    // Of a minimized window the taskbar keeps a place, of a closed one only the icon beside the clock is left.
    if (mac) presence!.putAway('owner');
    else host.hide();
    if (!own!.state.toldAboutClose) {
      own!.change({ toldAboutClose: true });
      notify(`${PRODUCT_NAME} 앱은 계속 일합니다`, `창을 닫아도 ${mac ? '메뉴 막대' : '알림 영역'} 아이콘에서 볼 수 있습니다.`);
    }
  });

  // The window comes first, so nothing that is slow or asks for something leaves the owner
  // without one.
  const away = settings.values.start_minimized || (startedAlone() && !RESTARTED.some((flag) => process.argv.includes(flag))) || process.argv.includes('--hidden');
  const loaded = host.loadURL(PAGE);
  await Promise.race([loaded, new Promise((done) => setTimeout(done, 5_000))]);
  times.done('page');
  // After an update the window is where it was before. The app works without one just as well.
  // One that was never shown is minimized without a flash. The owner may have opened it already.
  if (away) visible() || presence.putAway('command');
  else if (RESTARTED.some((flag) => process.argv.includes(flag))) host.showInactive();
  else host.show();

  machine = new Machine({
    engine: ENGINE,
    folder: app.getPath('userData'),
    window: () => (process.platform === 'win32' ? host.getNativeWindowHandle().readBigUInt64LE().toString() : undefined),
    tell: (reading) => {
      if (covered !== !reading) {
        covered = !reading;
        seen();
      }
      if (reading && !host.isDestroyed()) host.webContents.send('muselens:machine', reading);
    },
    failed: (error) => keepError(error, 'machine_unavailable'),
  });
  engine = new EngineBackend({
    updater,
    ask: askThrough(ENGINE, enrolled),
    askLibrary: askThrough(ENGINE, enrolled, SERVER),
    askVersion: () => askThrough(ENGINE, enrolled, '')(VERSION),
    pictures,
    judged,
    dropped,
    trial,
    settings,
    logs: central!,
    own,
    collections,
    network: () => net.isOnline(),
    room: () => hasRoom(app.getPath('userData')),
    report: reporter(join(helpers, nativeHost.program('command')), data, (file) => shell.showItemInFolder(file), keepError),
  });
  const packaged = app.isPackaged;
  if (mac && packaged) {
    const partition = join(app.getPath('userData'), LOGIN);
    // The question of macOS stops this process, so the window has to be drawn before.
    if (locked) await new Promise((done) => setTimeout(done, 500));
    if (!(await takeLoginAlong(partition, (value) => safeStorage.decryptString(value), withoutLogin))) {
      own.closed();
      app.relaunch();
      app.exit(0);
      return;
    }
  }
  const remote = session.fromPartition('persist:instagram-proof-v1');
  remote.setSpellCheckerLanguages([]);
  // Before its first page, and the photos are fetched under what the page says.
  remote.setUserAgent(browserName(remote.getUserAgent()));
  const told = hostInto(log!);
  await answers(remote);
  const lookSignedIn = watchLogin(remote, (signedIn) => engine?.signedIn(signedIn), (signedIn, why) =>
    log?.write('INFO', { code: signedIn ? 'login_there' : 'login_gone', why }));
  engine.host = await nativeHost.create(
    host,
    remote,
    {
      helpers,
      resources,
    },
    (state) => {
      told(state);
      engine!.publish(state);
    },
    {
      ...engine.live,
      trace: (frame, by) => {
        const job = frame.context.job_id;
        if (job !== undefined) log!.job = String(job);
        central!.trace(frame, by);
      },
      panicked: central!.panicked,
      chosen: () => settings.values,
    },
    (jpeg) => void (host.isDestroyed() || host.webContents.send('muselens:page', jpeg)),
  );
  requests = new Requests(engine, log!);
  central!.start(askThrough(ENGINE, enrolled, SERVER));
  if (trying) updater?.start(trying, trying);
  else updater?.start();
  lookSignedIn();
  if (hasIcons) tray = new TrayIcon(engine.view(), act);
  const leavesFormer = folder && leaveFormer(folder);
  const leavesCopies = leaveCopies();
  let last = engine.view();
  const note = runInto(log!);
  note(last);
  engine.subscribe((view) => {
    follow(last, view);
    note(view);
    leavesFormer?.(view);
    leavesCopies(view);
    last = view;
  });

  setApplicationMenu(() => open('settings'));
  await loaded;
  times.done('engine');
  nowReady();
  if (process.argv.includes('--updated')) engine.tell(`${CLIENT_VERSION} 버전으로 바뀌었습니다.`);
  const returned = process.argv.includes('--not-updated') && updater?.returned();
  if (returned) engine.tell(returned);
  else if (own.cutOff) {
    log!.write('WARN', { code: 'app_was_cut_off', working: own.state.working });
    if (own.state.working) engine.tell('앱이 갑자기 꺼졌습니다. 받은 사진은 그대로 있고, 하던 수집은 저절로 이어서 합니다.');
  }
  if (!hadData && !visible()) notify(`${PRODUCT_NAME} 앱을 켰습니다`, `창은 ${mac ? 'Dock이나 메뉴 막대' : '작업 표시줄이나 알림 영역'}의 아이콘을 누르면 열립니다.`);
  alarms = new Alarms(({ key, title, body, screen }) => notify(title, body, screen, key), kept('alarms.json'));
  setInterval(() => engine && alarms?.look(engine.view()), ALARMS_LOOK).unref();
  follow(last, last);
  seen();
  control = new Control({
    folder: operations,
    version: CLIENT_VERSION,
    requests,
    view: () => engine!.view(),
    trial: (from) => engine!.review.trialInNumbers(from),
    dropped: () => engine!.review.droppedInFiles(),
    machine: () => machine!.once(),
    subscribe: (listener) => engine!.subscribe(listener),
    open,
    window: () => ({ open: !!presence?.isOpen, ...(presence?.left === undefined ? {} : { seconds_left: Math.ceil(presence.left / 1000) }) }),
    putAway: () => presence?.putAway('command'),
    quit: () => app.quit(),
  });
  // Without it the app works as ever, only the command line does not reach it.
  await control.start().catch((error: unknown) => keepError(error, 'control_unavailable'));
  log!.write('INFO', { code: 'app_started', version: CLIENT_VERSION, build: CLIENT_BUILD, ...times.fields });
  if (mac && app.isPackaged) await removeFormerApp();
}

app.on('before-quit', (event) => {
  updater?.close();
  own?.closed();
  // Running work is stopped safely first, without a question.
  if (engine?.host && !quitting) {
    event.preventDefault();
    quitTask ??= engine.host.controller
      .close()
      .catch(() => undefined)
      .then(() => {
        quitting = true;
        engine?.host?.dispose();
        app.quit();
      });
    return;
  }
  quitting = true;
  screenAgain?.close();
  presence?.close();
  control?.close();
  if (requests) log?.write('INFO', { code: 'app_ended' });
  central?.close();
  engine?.close();
  tray?.destroy();
  writeWaiting();
});
// Why a page of Instagram or a helping process of Chromium ended. The engine opens the page again.
app.on('web-contents-created', (_event, contents) => {
  // Not of a page that the app works in, where it scrolls by itself.
  contents.on('input-event', (_input, input) => contents.isOffscreen() || presence?.input(input));
  contents.on('render-process-gone', (_gone, { reason, exitCode }) => {
    if (contents !== window?.webContents) log?.write('WARN', { code: 'page_ended', reason, exit_code: exitCode });
  });
});
app.on('child-process-gone', (_event, { type, name, reason, exitCode }) => {
  if (reason !== 'clean-exit') log?.write('WARN', { code: 'process_ended', type, name, reason, exit_code: exitCode });
});
app.on('activate', () => open());
app.on('second-instance', (_event, words) => words.includes('--hidden') || open());
void app
  .whenReady()
  .then(() => (failed ? undefined : start()))
  .catch(cannotStart);
