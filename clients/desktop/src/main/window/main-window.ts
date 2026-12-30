/** The window of the app, what its screens may read, and its menu. */
import { BrowserWindow, Menu, nativeTheme, net, screen, session, type Session } from 'electron';
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { PRODUCT_NAME } from '../../shared/release';
import { say } from '../../shared/words/say';

export const PAGE = 'app://muselens/index.html';
const ASSETS = new Set(['index.html', 'ui.js', 'ui.css']);
const mac = process.platform === 'darwin';

/** The screens read the files of the app and the pictures it keeps, and nothing outside. */
export function screenSession(ui: string, pictureAt: (address: string) => Uint8Array | undefined): Session {
  const screens = session.fromPartition('muselens-control');
  screens.setPermissionRequestHandler((_contents, _permission, done) => done(false));
  screens.setPermissionCheckHandler(() => false);
  // Otherwise Electron downloads spelling dictionaries from Google by itself.
  screens.setSpellCheckerLanguages([]);
  session.defaultSession.setSpellCheckerLanguages([]);
  screens.protocol.handle('app', (request) => {
    const picture = pictureAt(request.url);
    if (picture) return new Response(new Uint8Array(picture), { headers: { 'content-type': 'image/jpeg' } });
    const url = new URL(request.url);
    const file = url.pathname.slice(1);
    const font = /^[\w.-]+\.woff2$/.test(file) && existsSync(join(ui, file));
    if (url.host !== 'muselens' || (!ASSETS.has(file) && !font))
      return new Response(null, { status: 404 });
    return net.fetch(pathToFileURL(join(ui, file)).toString());
  });
  // The screens of the app reach nothing outside. The Instagram page has its own session.
  screens.webRequest.onBeforeRequest((details, done) =>
    done({ cancel: !/^(app:\/\/muselens\/|data:|devtools:)/.test(details.url) }),
  );
  return screens;
}

/** Before the first page is there. */
export const background = () => (nativeTheme.shouldUseDarkColors ? '#14152b' : '#eef0f8');

const overlay = () => ({
  color: nativeTheme.shouldUseDarkColors ? '#1e2040' : '#ffffff',
  symbolColor: nativeTheme.shouldUseDarkColors ? '#f3f3fc' : '#191a33',
  height: 59,
});

export function createWindow(screens: Session, preload: string): BrowserWindow {
  // As large as the screens are drawn for, when the display has that much room.
  const room = screen.getPrimaryDisplay().workAreaSize;
  const window = new BrowserWindow({
    title: PRODUCT_NAME,
    width: Math.min(1600, Math.max(720, room.width - 40)),
    height: Math.min(1000, Math.max(600, room.height - 20)),
    minWidth: 720,
    minHeight: 600,
    show: false,
    paintWhenInitiallyHidden: true,
    backgroundColor: background(),
    ...(mac
      ? { titleBarStyle: 'hiddenInset' as const, trafficLightPosition: { x: 18, y: 22 } }
      : { titleBarStyle: 'hidden' as const, titleBarOverlay: overlay() }),
    webPreferences: {
      session: screens,
      preload,
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      backgroundThrottling: false,
      spellcheck: false,
    },
  });
  window.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  window.webContents.on('will-navigate', (event) => event.preventDefault());
  if (!mac) nativeTheme.on('updated', () => window.isDestroyed() || window.setTitleBarOverlay(overlay()));
  return window;
}

export function setApplicationMenu(openSettings: () => void) {
  Menu.setApplicationMenu(
    mac
      ? Menu.buildFromTemplate([
          {
            label: PRODUCT_NAME,
            submenu: [
              { role: 'about' },
              { type: 'separator' },
              { label: say('Settings…'), accelerator: 'Command+,', click: openSettings },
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
}
