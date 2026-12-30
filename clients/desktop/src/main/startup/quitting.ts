/** The end of the app. */
import { app } from 'electron';
import { writeWaiting } from '../base/small-file';
import type { DataFolder } from './data-folder';
import type { Running } from './running';

export function endsSafely(running: Running, folder: DataFolder | undefined) {
  let ending: Promise<void> | undefined;
  app.on('before-quit', (event) => {
    const { engine } = running;
    running.updater?.close();
    running.own?.closed();
    // Running work is stopped safely first, without a question.
    if (engine?.host && !running.quitting) {
      event.preventDefault();
      ending ??= engine.host.controller
        .close()
        .catch(() => undefined)
        .then(() => {
          running.quitting = true;
          engine.host?.dispose();
          app.quit();
        });
      return;
    }
    running.quitting = true;
    running.window?.close();
    running.control?.close();
    if (running.requests) folder?.log.write('INFO', { code: 'app_ended' });
    folder?.central.close();
    engine?.close();
    running.follower?.close();
    writeWaiting();
  });
}
