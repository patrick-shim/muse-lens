// The host of the app: the Instagram page, the engine, and the folder they share.
import { join } from 'node:path';
import { BrowserHost } from './browser/browser';
import { Controller } from './controller/controller';
import { exact, object } from './base/protocol';
import { Storage } from './base/storage';
import type { HostSystem } from './base/system';
import type { HostModule } from './base/types';

export function hostOf(system: HostSystem): HostModule {
  let storage: Storage;
  return {
    program: system.program,
    prepare(helpers, data, trial) {
      system.begin(helpers);
      storage = new Storage(data, system.files, trial ? undefined : system.earlierSettings);
      system.files.directory(storage.chromium, true);
      system.files.directory(join(storage.operations, 'crashes'), true);
      return { userData: storage.chromium, operations: storage.operations };
    },
    async create(window, remote, paths, publish, live, picture) {
      let controller: Controller | undefined;
      const browser = new BrowserHost(
        window,
        remote,
        (patch) => controller?.browserChanged(patch),
        (input) => controller?.trace(input),
        (said) => controller?.slowedDown(said),
        picture,
        (message) => controller?.browserNote(message),
      );
      // Until the screen names a place for it, the empty page covers nothing.
      browser.setViewport({ x: 0, y: 0, width: 1, height: 1, visible: false });
      const owner = new Controller(
        window,
        browser,
        system,
        storage,
        {
          engine: join(paths.helpers, system.program('engine')),
          processor: join(paths.helpers, system.program('processor')),
          resources: paths.resources,
        },
        publish,
        live,
      );
      controller = owner;
      await owner.initialize();
      const captions = system.captionProgram?.(storage, paths.helpers);
      captions?.renew();
      return {
        controller: owner,
        setViewport(value) {
          const bounds = object(value);
          exact(bounds, ['x', 'y', 'width', 'height', 'visible']);
          return browser.setViewport(bounds as never);
        },
        setHandsOn: (on, lent) => browser.setHandsOn(on, lent),
        touched: () => browser.touched,
        presentation() {
          browser.layout();
          owner.presentation();
        },
        dispose: () => browser.dispose(),
        ...(captions ? { captions } : {}),
      };
    },
  };
}
