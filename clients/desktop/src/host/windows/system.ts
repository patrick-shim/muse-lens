import { release } from 'node:os';
import { isAbsolute, join } from 'node:path';
import { windowsProgram } from '../programs';
import type { HostSystem } from '../system';
import { captionCommand, WindowsCaptionDesk } from './captions';
import { files, filesThrough } from './files';

export const windows: HostSystem = {
  name: 'windows',
  files,
  programs: {
    environment() {
      const system = process.env['SystemRoot'];
      return {
        ...(system && isAbsolute(system) ? { SystemRoot: system, PATH: join(system, 'System32') } : {}),
        MUSELENS_HOST_OS_VERSION: release(),
      };
    },
    // Windows has no polite signal: every one of them ends a program at once. So the engine is
    // told on its input, which stays open for its cleanup and its last word.
    endings: [
      { after: 0, by: 'word' },
      { after: 60_000, by: 'SIGKILL' },
    ],
    localPaths: /(?:[a-z]:[\\/]|\\\\)\S+/gi,
  },
  program: windowsProgram,
  // The engine creates the folders with the access lists it later insists on, so this comes
  // before Electron writes anything.
  begin: (helpers) => filesThrough(join(helpers, windowsProgram('engine'))),
  earlierSettings: () => ({}),
  captionCommand,
  captionDesk: (needs) => new WindowsCaptionDesk(needs),
};
