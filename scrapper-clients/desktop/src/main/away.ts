import type { BrowserWindow } from 'electron';

/**
 * Takes the window out of sight when the owner closes it. Windows draws a hidden window about
 * once a second once another page was opened, which made collecting four times slower there.
 * A minimized window keeps its pace (BrowserHost.keepDrawing), so on Windows the window is
 * minimized and leaves the taskbar. It looks closed either way.
 */
export function putAway(window: BrowserWindow, platform: NodeJS.Platform = process.platform): void {
  if (platform !== 'win32') {
    window.hide();
    return;
  }
  window.setSkipTaskbar(true);
  window.minimize();
}

/** Brings the window back, however it went away. */
export function bringBack(window: BrowserWindow, platform: NodeJS.Platform = process.platform): void {
  if (platform === 'win32') window.setSkipTaskbar(false);
  if (window.isMinimized()) window.restore();
  window.show();
  window.focus();
}
