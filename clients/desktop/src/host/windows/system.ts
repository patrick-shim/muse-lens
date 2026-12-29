import { execFile } from 'node:child_process';
import { release } from 'node:os';
import { dirname, isAbsolute, join } from 'node:path';
import { captionCommand, CaptionComputers } from '../captions/desk';
import { CaptionFolder } from '../captions/program';
import { windowsProgram } from '../base/programs';
import type { HostSystem } from '../base/system';
import { captionFiles, files, filesThrough } from './files';

const name = windowsProgram('captions');
/** The engine has the Task Scheduler start the program, and only that of the installed app. */
const keep = (root: string, helpers: string) =>
  void execFile(join(helpers, windowsProgram('engine')), ['caption-home', root, 'keep'], { windowsHide: true }, () => undefined);
const program = (root: string, helpers: string) =>
  new CaptionFolder(join(root, 'Captions'), helpers, { ours: name, kept: name }, () => keep(root, helpers));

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
  captionDesk(needs) {
    const { root } = needs.storage;
    return new CaptionComputers(needs, { root, files: captionFiles, program: join(root, 'Captions', name) }, () => program(root, dirname(needs.engine)).renew());
  },
  captionProgram: (storage, helpers) => program(storage.root, helpers),
};
