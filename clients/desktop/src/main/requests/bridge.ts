/** What the screen of the app may ask for. Nothing else in the app answers a page. */
import { ipcMain, type BrowserWindow } from 'electron';
import { parseProfileRequest } from './commands';
import type { EngineBackend } from '../collecting/engine-backend';
import { problemWords } from '../collecting/engine-view';
import { PAGE } from '../window/main-window';
import type { Requests } from './requests';

export function answerScreen(
  host: BrowserWindow,
  parts: {
    engine: () => EngineBackend | undefined;
    requests: () => Requests | undefined;
    /** Until then the screen says that the app is getting ready. */
    ready: Promise<void>;
  },
) {
  const authorize = (event: Electron.IpcMainInvokeEvent) => {
    if (event.sender !== host.webContents || event.senderFrame?.url !== PAGE)
      throw new Error('Request from an unknown page');
  };
  ipcMain.handle('muselens:view', async (event) => {
    authorize(event);
    await parts.ready;
    return parts.engine()!.view();
  });
  ipcMain.handle('muselens:viewport', (event, value: unknown) => {
    authorize(event);
    try {
      return parts.engine()?.host?.setViewport(value) ?? false;
    } catch {
      return false;
    }
  });
  ipcMain.handle('muselens:command', async (event, value: unknown) => {
    authorize(event);
    const engine = parts.engine();
    if (!engine?.host) return;
    // The screen sees the end of it in the next view. Nobody may press a button that does nothing and says nothing.
    if (!(await parts.requests()?.screen(value)) && !engine.view().said) engine.tell(problemWords('not_understood'));
  });
  ipcMain.handle('muselens:profiles', (event, value: unknown) => {
    authorize(event);
    const request = parseProfileRequest(value);
    if (!request) throw new Error('Unknown request');
    return parts.requests()!.profiles(request, 'screen');
  });

  ipcMain.handle('muselens:trial', (event) => {
    authorize(event);
    return parts.engine()?.review.trial() ?? [];
  });
  ipcMain.handle('muselens:dropped', (event) => {
    authorize(event);
    return parts.engine()?.review.dropped() ?? [];
  });
}
