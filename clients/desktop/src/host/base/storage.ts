// The folders of the app and the few settings the host keeps.
import { isAbsolute, join, resolve } from 'node:path';
import type { Preferences } from './contracts';
import { ClientFault, object, username } from './protocol';
import { putAside } from './put-aside';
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
    const values = this.read();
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
  /** Damaged, it is put aside: it holds nothing that the app could not start without. */
  private read(): Record<string, unknown> {
    try {
      return object(this.files.read(this.preferencesPath) ?? {});
    } catch (error) {
      // Any other fault is about who may read or write it.
      if (!(error instanceof ClientFault && error.code === 'protocol')) throw error;
      const kept = putAside(this.preferencesPath);
      console.error(kept ? `Not readable, put aside as ${kept}: ${this.preferencesPath}` : `Not readable: ${this.preferencesPath}`);
      return {};
    }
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
