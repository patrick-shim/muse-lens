// The folders of the app and the few settings the host keeps.
import { isAbsolute, join, resolve } from 'node:path';
import type { Preferences } from './contracts';
import { ClientFault, object, username } from './protocol';
import type { PrivateFiles } from './system';

export interface StoredPreferences {
  settings: Preferences;
  selectedProfile: string;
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
    /** What an earlier version left elsewhere. Another data folder has nothing to do with it. */
    private readonly earlier: () => Record<string, unknown> = () => ({}),
  ) {
    files.directory(root, true);
    this.bootstrapDefault = join(root, 'data', 'client', 'bootstrap.toml');
    this.chromium = join(root, 'Chromium');
    this.operations = join(root, 'Operations');
    this.preferencesPath = join(root, 'preferences.json');
    files.directory(this.operations, true);
  }
  load(): StoredPreferences {
    let values = this.earlier();
    const stored = this.files.read(this.preferencesPath);
    if (stored !== null) values = { ...values, ...object(stored) };
    const theme = values['theme'],
      layout = values['workspaceLayout'],
      motion = values['motion'];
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
        theme: theme === 'light' || theme === 'dark' ? theme : 'system',
        layout: layout === 'compact' || layout === 'desktop' ? layout : 'automatic',
        motion: motion === 'reduced' ? 'reduced' : 'system',
      },
      selectedProfile: username(values['selectedServerProfile'])
        ? values['selectedServerProfile']
        : '',
      bootstrap: typeof bootstrap === 'string' ? bootstrap : this.bootstrapDefault,
    };
  }
  save(value: StoredPreferences): void {
    this.files.write(this.preferencesPath, {
      extensiveTracing: value.settings.extensiveTracing,
      theme: value.settings.theme,
      workspaceLayout: value.settings.layout,
      motion: value.settings.motion,
      selectedServerProfile: value.selectedProfile,
      bootstrapPath: value.bootstrap,
    });
  }
}
