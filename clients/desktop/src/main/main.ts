import { app, BrowserWindow, dialog, ipcMain, Menu, nativeTheme, net, Notification, powerMonitor, powerSaveBlocker, protocol, safeStorage, screen, session, shell } from 'electron';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { format } from 'node:util';
import { keepsAwake, notification, progressShare, type MenuAction } from '../shared/presentation';
import { PRODUCT_BUILD, PRODUCT_NAME, PRODUCT_VERSION } from '../shared/release';
import type { AppView, Screen } from '../shared/view';
import { host as nativeHost } from '#host';
import { bringBack, putAway } from './away';
import { parseCommand, parseProfileRequest } from './commands';
import { Control } from './control';
import { copyBefore, finishPutBack } from './data-copy';
import { askThrough } from './directory';
import { Collections } from './collections';
import { EngineBackend } from './engine-backend';
import { appFolder, folderNews, forgetFormer, moveLater, type AppFolder } from './former';
import { FORMER_KEY_OWNER, formerApp } from './former-app';
import { hostInto, Log, runInto } from './log';
import { hasLockedLogin, takeLoginAlong } from './login-copy';
import { Judged } from './judged';
import { PhotoTrial } from './photo-trial';
import { Own } from './own';
import { Pictures } from './pictures';
import { Machine } from './machine';
import { Requests } from './requests';
import { ScreenAgain } from './screen-again';
import { runsSilently } from './second-start';
import { TrayIcon } from './tray';
import { Updater } from './updater';

/** Where Chromium keeps the login, in its own folder. */
const LOGIN = join('Partitions', 'instagram-proof-v1');
const PAGE = 'app://muselens/index.html';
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
let engine: EngineBackend | undefined;
/** Keeps what went wrong in the log. */
function keepError(error: unknown, code = 'error') {
  const text = format(error);
  process.stderr.write(`${text}\n`);
  log?.write('ERROR', { code, version: PRODUCT_VERSION, build: PRODUCT_BUILD, message: text.slice(0, 4_000) });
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

/** Nothing was changed, and the owner is told so. */
function cannotStart(error: unknown, why = '') {
  keepError(error, 'cannot_start');
  // The message waits for the owner, so another start of the app must not wait for this one.
  app.releaseSingleInstanceLock();
  if (app.isPackaged)
    dialog.showErrorBox(`${PRODUCT_NAME} 앱을 시작하지 못했습니다`, `${why}사진, 로그인, 이어서 할 작업은 그대로 있습니다.`);
  app.exit(1);
}

app.setName(PRODUCT_NAME);
app.setAboutPanelOptions({ applicationName: PRODUCT_NAME, applicationVersion: PRODUCT_VERSION, version: String(PRODUCT_BUILD) });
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
  folder = wanted === undefined ? appFolder(ENGINE, (former) => copyBefore(manifest.version, former, true)) : undefined;
  data = wanted ?? folder!.data;
  finishPutBack(data);
  hadData = existsSync(data);
  const folders = nativeHost.prepare(helpers, data, !app.isPackaged);
  operations = folders.operations;
  log = new Log(join(operations, 'logs'));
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
  cannotStart(error);
}
if (process.platform === 'win32')
  app.setAppUserModelId('kr.co.neostation.MuseLens');
protocol.registerSchemesAsPrivileged([
  { scheme: 'app', privileges: { standard: true, secure: true } },
]);
let window: BrowserWindow | undefined;
let screenAgain: ScreenAgain | undefined;
let requests: Requests | undefined;
let control: Control | undefined;
let quitTask: Promise<void> | undefined;
let tray: TrayIcon | undefined;
let awake: number | undefined;
let quitting = false;
let machine: Machine | undefined;
let toldAboutClose = false;
/** A notification is kept until it is gone, or the system may drop its click. */
let shown: Notification | undefined;

function open(screen?: Screen) {
  if (!window || window.isDestroyed()) return;
  bringBack(window);
  screenAgain?.opened();
  if (screen) window.webContents.send('muselens:screen', screen);
}

function notify(title: string, body: string, screen: Screen = 'collect') {
  log?.write('INFO', { code: 'notified', title });
  // For a notification Electron puts a shortcut into the Start menu of Windows and itself into
  // the registry, in the name of the app. A copy that is not installed leaves the computer as it was.
  if (!app.isPackaged || !Notification.isSupported()) return;
  shown = new Notification({ title, body });
  shown.on('click', () => open(screen));
  shown.show();
}

const work = () => (['starting', 'working', 'stopping'].includes(engine?.host?.controller.state.run.phase ?? '') ? 'run' : 'none');
/** Also in another program: the window closes and comes back. A trial of the line waits for
 * the owner, and would be lost. */
const inUse = () => powerMonitor.getSystemIdleTime() < AWAY_SECONDS || engine?.view().trial?.state === 'looking';
const visible = () => !!window && !window.isDestroyed() && window.isVisible() && !window.isMinimized();

function createUpdater() {
  const windows = process.platform === 'win32';
  const controller = () => engine?.host?.controller;
  return new Updater({
    engine: ENGINE,
    app: windows ? dirname(process.execPath) : dirname(dirname(process.resourcesPath)),
    data,
    build: PRODUCT_BUILD,
    enrolled: () => controller()?.enrolled ?? null,
    work,
    makeWay: () => controller()?.makeWay(),
    inUse,
    visible,
    asks: (version) => notify(`새 버전 ${version}이 있습니다`, '이번 버전은 직접 누르셔야 바뀝니다. 설정의 업데이트를 열어 주세요.', 'settings'),
    quit: () => app.quit(),
    changed: () => engine?.changed(),
  });
}

// From here on things happen while the lines below are still to come, and in the built program a
// line that has not come yet is only `undefined`. So nothing here is used above its own line,
// which `npm run check` sees to.
let updater: Updater | undefined;
if (await runsSilently(operations)) {
  log?.write('WARN', { code: 'second_start_refused', version: PRODUCT_VERSION, build: PRODUCT_BUILD });
  if (app.isPackaged && !process.argv.includes('--hidden'))
    dialog.showErrorBox(
      `${PRODUCT_NAME} 앱이 이미 켜져 있습니다`,
      '켜져 있는 앱이 바빠서 아직 대답하지 않습니다. 하던 일을 끊지 않으려고 새로 열지 않았습니다. 잠시 뒤 다시 열어 주세요.',
    );
  app.exit(1);
} else if (!app.requestSingleInstanceLock()) app.exit(0);
else {
  // Beside somebody who uses this Mac a test neither comes to the front nor into the Dock.
  if (!app.isPackaged && process.argv.includes('--hidden')) app.setActivationPolicy?.('accessory');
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
  if (app.isPackaged && before.settings.autoResume !== view.settings.autoResume)
    app.setLoginItemSettings({ openAtLogin: view.settings.autoResume, args: ['--hidden'] });
  const message = notification(before, view);
  if (message) notify(message.title, message.body);
}

const overlay = () => ({
  color: nativeTheme.shouldUseDarkColors ? '#1e2040' : '#ffffff',
  symbolColor: nativeTheme.shouldUseDarkColors ? '#f3f3fc' : '#191a33',
  height: 59,
});

/** macOS gave no key for the login of the earlier version. True goes on without it. */
const withoutLogin = async () => {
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
      const before = process.argv.slice(1).filter((word) => !['--updated', '--not-updated', '--moved', '--hidden'].includes(word));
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
      () => notify(`이제 ${PRODUCT_NAME} 앱만 쓰면 됩니다`, `이전 이름의 ${name} 앱은 휴지통으로 옮겼습니다.`),
      () => notify(`이전 이름의 ${name} 앱을 지워 주세요`, '응용 프로그램 폴더에서 휴지통으로 옮기면 됩니다. 로그인과 사진은 그대로 있습니다.'),
    );
  } catch (error: unknown) {
    console.error(error);
  }
}

async function start() {
  const assets = new Set(['index.html', 'ui.js', 'ui.css']);
  const ui = join(root, 'out', 'ui');
  const screens = session.fromPartition('muselens-control');
  screens.setPermissionRequestHandler((_contents, _permission, done) => done(false));
  screens.setPermissionCheckHandler(() => false);
  // Otherwise Electron downloads spelling dictionaries from Google by itself.
  screens.setSpellCheckerLanguages([]);
  session.defaultSession.setSpellCheckerLanguages([]);
  const kept = (name: string) => join(app.getPath('userData'), name);
  const pictures = new Pictures(kept('recent-photos'));
  const judged = new Judged(kept('judged-photos'));
  const resources = app.isPackaged ? join(process.resourcesPath, 'processing') : process.env['MUSELENS_RESOURCES']!;
  const enrolled = () => engine?.host?.controller.enrolled ?? null;
  const trial = new PhotoTrial({
    engine: ENGINE,
    processor: join(helpers, nativeHost.program('processor')),
    resources,
    folder: kept('photo-trial'),
    enrolled,
    ended: (facts) => log?.write(['done', 'stopped', 'closed'].includes(facts.result) ? 'INFO' : 'WARN', { code: 'photo_trial_ended', ...facts }),
  });
  screens.protocol.handle('app', (request) => {
    const picture = pictures.read(request.url) ?? judged.read(request.url) ?? trial.read(request.url);
    if (picture) return new Response(new Uint8Array(picture), { headers: { 'content-type': 'image/jpeg' } });
    const url = new URL(request.url);
    const file = url.pathname.slice(1);
    const font = /^[\w.-]+\.woff2$/.test(file) && existsSync(join(ui, file));
    if (url.host !== 'muselens' || (!assets.has(file) && !font))
      return new Response(null, { status: 404 });
    return net.fetch(pathToFileURL(join(ui, file)).toString());
  });
  // The screens of the app reach nothing outside. The Instagram page has its own session.
  screens.webRequest.onBeforeRequest((details, done) =>
    done({ cancel: !/^(app:\/\/muselens\/|data:|devtools:)/.test(details.url) }),
  );

  const mac = process.platform === 'darwin';
  // As large as the screens are drawn for, when the display has that much room.
  const room = screen.getPrimaryDisplay().workAreaSize;
  window = new BrowserWindow({
    title: PRODUCT_NAME,
    width: Math.min(1600, Math.max(720, room.width - 40)),
    height: Math.min(1000, Math.max(600, room.height - 20)),
    minWidth: 720,
    minHeight: 600,
    show: false,
    paintWhenInitiallyHidden: true,
    backgroundColor: nativeTheme.shouldUseDarkColors ? '#14152b' : '#eef0f8',
    ...(mac
      ? { titleBarStyle: 'hiddenInset' as const, trafficLightPosition: { x: 18, y: 22 } }
      : { titleBarStyle: 'hidden' as const, titleBarOverlay: overlay() }),
    webPreferences: {
      session: screens,
      preload: join(root, 'out', 'preload.cjs'),
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      backgroundThrottling: false,
      spellcheck: false,
    },
  });
  const host = window;
  screenAgain = new ScreenAgain({
    load: () => host.loadURL(PAGE),
    cover: () => void engine?.host?.setViewport({ x: 0, y: 0, width: 1, height: 1, visible: false }),
    ended: ({ reason, exitCode }, again) =>
      log?.write('ERROR', { code: 'screen_ended', reason, exit_code: exitCode, opens_again: again, version: PRODUCT_VERSION, build: PRODUCT_BUILD }),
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
  host.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  host.webContents.on('will-navigate', (event) => event.preventDefault());
  if (!mac) nativeTheme.on('updated', () => host.isDestroyed() || host.setTitleBarOverlay(overlay()));

  const authorize = (event: Electron.IpcMainInvokeEvent) => {
    if (event.sender !== host.webContents || event.senderFrame?.url !== PAGE)
      throw new Error('Request from an unknown page');
  };
  // Until then the screen says that the app is getting ready.
  let nowReady = () => {};
  const ready = new Promise<void>((done) => (nowReady = done));
  ipcMain.handle('muselens:view', async (event) => {
    authorize(event);
    await ready;
    return engine!.view();
  });
  ipcMain.handle('muselens:viewport', (event, value: unknown) => {
    authorize(event);
    try {
      return engine?.host?.setViewport(value) ?? false;
    } catch {
      return false;
    }
  });
  ipcMain.handle('muselens:command', (event, value: unknown) => {
    authorize(event);
    const command = parseCommand(value);
    if (!command) throw new Error('Unknown request');
    // The screen sees the end of it in the next view.
    if (engine?.host) void requests?.command(command, 'screen');
  });
  ipcMain.handle('muselens:profiles', (event, value: unknown) => {
    authorize(event);
    const request = parseProfileRequest(value);
    if (!request) throw new Error('Unknown request');
    return requests!.profiles(request, 'screen');
  });

  ipcMain.handle('muselens:trial', (event) => {
    authorize(event);
    return engine?.trial() ?? [];
  });

  const presented = () => engine?.host?.presentation();
  for (const name of ['minimize', 'restore', 'maximize', 'unmaximize', 'hide', 'show', 'focus', 'blur', 'resize'] as const)
    host.on(name as 'show', presented);
  for (const name of ['minimize', 'restore', 'hide', 'show', 'focus'] as const)
    host.on(name as 'show', () => {
      // On macOS `hide` comes for a covered window, too, which still calls itself visible.
      covered = process.platform === 'darwin' && (name === 'hide' || name === 'minimize');
      seen();
    });

  // Alt+Tab also brings it back, and then it belongs on the taskbar again.
  if (process.platform === 'win32') host.on('restore', () => host.setSkipTaskbar(false));

  host.on('close', (event) => {
    if (quitting) return;
    event.preventDefault();
    // Hiding a full screen window of macOS leaves a black screen behind.
    if (host.isFullScreen()) {
      host.once('leave-full-screen', () => putAway(host));
      host.setFullScreen(false);
    } else putAway(host);
    if (!toldAboutClose) {
      toldAboutClose = true;
      notify(`${PRODUCT_NAME} 앱은 계속 일합니다`, `창을 닫아도 ${mac ? '메뉴 막대' : '알림 영역'} 아이콘에서 볼 수 있습니다.`);
    }
  });

  // The window comes first, so nothing that is slow or asks for something leaves the owner
  // without one.
  const hidden = process.argv.includes('--hidden') || (mac && app.getLoginItemSettings().wasOpenedAtLogin);
  const loaded = host.loadURL(PAGE);
  await Promise.race([loaded, new Promise((done) => setTimeout(done, 5_000))]);
  // After an update the window is where it was before.
  if (hidden) putAway(host);
  else if (['--updated', '--not-updated', '--moved'].some((flag) => process.argv.includes(flag))) host.showInactive();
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
    askLibrary: askThrough(ENGINE, enrolled, '/api/v1'),
    pictures,
    judged,
    trial,
    own: new Own(kept('app-settings.json')),
    collections: new Collections(kept('collections.json')),
  });
  const packaged = app.isPackaged;
  if (mac && packaged) {
    const partition = join(app.getPath('userData'), LOGIN);
    // The question of macOS stops this process, so the window has to be drawn before.
    if (locked) await new Promise((done) => setTimeout(done, 500));
    if (!(await takeLoginAlong(partition, (value) => safeStorage.decryptString(value), withoutLogin))) {
      app.relaunch();
      app.exit(0);
      return;
    }
  }
  const remote = session.fromPartition('persist:instagram-proof-v1');
  remote.setSpellCheckerLanguages([]);
  const told = hostInto(log!);
  await answers(remote);
  const lookSignedIn = () =>
    void remote.cookies
      .get({ url: 'https://www.instagram.com/', name: 'sessionid' })
      .then((found) => engine?.signedIn(found.some((cookie) => cookie.value !== '')), console.error);
  remote.cookies.on('changed', (_event, cookie) => {
    if (cookie.name === 'sessionid') lookSignedIn();
  });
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
    engine.live,
  );
  requests = new Requests(engine, log!);
  if (trying) updater?.start(trying, trying);
  else updater?.start();
  lookSignedIn();
  tray = new TrayIcon(engine.view(), act);
  const leavesFormer = folder && leaveFormer(folder);
  let last = engine.view();
  const note = runInto(log!);
  note(last);
  engine.subscribe((view) => {
    follow(last, view);
    note(view);
    leavesFormer?.(view);
    last = view;
  });

  Menu.setApplicationMenu(
    mac
      ? Menu.buildFromTemplate([
          {
            label: PRODUCT_NAME,
            submenu: [
              { role: 'about' },
              { type: 'separator' },
              { label: '설정…', accelerator: 'Command+,', click: () => open('settings') },
              { type: 'separator' },
              { role: 'hide' },
              { role: 'hideOthers' },
              { role: 'unhide' },
              { type: 'separator' },
              { role: 'quit' },
            ],
          },
          { role: 'editMenu' },
          { role: 'windowMenu' },
        ])
      : null,
  );
  await loaded;
  nowReady();
  if (process.argv.includes('--updated')) notify('새 버전으로 바뀌었습니다', `이제 ${PRODUCT_VERSION} 버전입니다.`);
  follow(last, last);
  seen();
  control = new Control({
    folder: operations,
    version: PRODUCT_VERSION,
    requests,
    view: () => engine!.view(),
    trial: (from) => engine!.trialInNumbers(from),
    machine: () => machine!.once(),
    subscribe: (listener) => engine!.subscribe(listener),
    open,
    quit: () => app.quit(),
  });
  // Without it the app works as ever, only the command line does not reach it.
  await control.start().catch((error: unknown) => keepError(error, 'control_unavailable'));
  log!.write('INFO', { code: 'app_started', version: PRODUCT_VERSION, build: PRODUCT_BUILD });
  if (mac && app.isPackaged) await removeFormerApp();
}

app.on('before-quit', (event) => {
  updater?.close();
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
  control?.close();
  if (requests) log?.write('INFO', { code: 'app_ended' });
  engine?.close();
  tray?.destroy();
});
// Why a page of Instagram or a helping process of Chromium ended. The engine opens the page again.
app.on('web-contents-created', (_event, contents) => {
  contents.on('render-process-gone', (_gone, { reason, exitCode }) => {
    if (contents !== window?.webContents) log?.write('WARN', { code: 'page_ended', reason, exit_code: exitCode });
  });
});
app.on('child-process-gone', (_event, { type, name, reason, exitCode }) => {
  if (reason !== 'clean-exit') log?.write('WARN', { code: 'process_ended', type, name, reason, exit_code: exitCode });
});
app.on('activate', () => open());
app.on('second-instance', () => open());
void app
  .whenReady()
  .then(start)
  .catch(cannotStart);
