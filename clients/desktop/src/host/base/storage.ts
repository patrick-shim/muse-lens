// The folders of the app and the few settings the host keeps.
import { isAbsolute, join, resolve } from 'node:path';
import type { Preferences } from './contracts';
import { ClientFault, object, username } from './protocol';
import type { PrivateFiles } from './system';

export interface StoredPreferences {
  settings: Preferences;
  selectedProfile: string;
  /** Every profile was chosen, not that one. */
  everybody?: boolean;
  bootstrap: string;
}
export class Storage {
  readonly bootstrapDefault: string;
  readonly chromium: string;
  readonly operations: string;
  readonly preferencesPath: string;
  constructor(
    readonly root: string,
    readonly files: PrivateFiles,
  ) {
    files.directory(root, true);
    this.bootstrapDefault = join(root, 'data', 'client', 'bootstrap.toml');
    this.chromium = join(root, 'Chromium');
    this.operations = join(root, 'Operations');
    this.preferencesPath = join(root, 'preferences.json');
    files.directory(this.operations, true);
  }
  load(): StoredPreferences {
    const stored = this.files.read(this.preferencesPath);
    const values: Record<string, unknown> = stored === null ? {} : object(stored);
    const bootstrap = values['bootstrapPath'];
    if (
      bootstrap !== undefined &&
      (typeof bootstrap !== 'string' ||
        !isAbsolute(bootstrap) ||
        resolve(bootstrap) !== bootstrap ||
        /[\x00-\x1f\x7f]/.test(bootstrap))
    )
      throw new ClientFault('configuration');
    return {
      settings: {
        extensiveTracing: values['extensiveTracing'] === true,
      },
      selectedProfile: username(values['selectedServerProfile'])
        ? values['selectedServerProfile']
        : '',
      everybody: values['everyProfile'] === true,
      bootstrap: typeof bootstrap === 'string' ? bootstrap : this.bootstrapDefault,
    };
  }
  save(value: StoredPreferences): void {
    this.files.write(this.preferencesPath, {
      extensiveTracing: value.settings.extensiveTracing,
      selectedServerProfile: value.selectedProfile,
      everyProfile: value.everybody === true,
      bootstrapPath: value.bootstrap,
    });
  }
}
