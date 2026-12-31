import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { keepCaptions } from '../captions/computers';
import { captionCommand, CaptionComputers } from '../captions/desk';
import { CaptionFolder } from '../captions/program';
import { macProgram } from '../base/programs';
import type { HostSystem } from '../base/system';
import { files } from './files';

const name = macProgram('captions');

/** The engine has launchd start the program, and only that of the installed app. */
const program = (root: string, helpers: string) =>
  new CaptionFolder(join(root, 'Captions'), helpers, { ours: name, kept: name }, () => keepCaptions(root, join(helpers, macProgram('engine'))));

export const mac: HostSystem = {
  name: 'mac',
  files,
  programs: {
    environment: () => ({ PATH: '/usr/bin:/bin', HOME: homedir(), LANG: 'en_US.UTF-8' }),
    endings: [
      { after: 0, by: 'SIGINT' },
      { after: 60_000, by: 'SIGTERM' },
      { after: 70_000, by: 'SIGKILL' },
    ],
    localPaths: /\/(?:Users|home|mnt|Volumes)\/\S+/g,
  },
  program: macProgram,
  begin() {
    process.umask(0o077);
  },
  captionCommand,
  captionDesk(needs) {
    const { root } = needs.storage;
    return new CaptionComputers(needs, { root, files, program: join(root, 'Captions', name) }, () => program(root, dirname(needs.engine)).renew());
  },
  captionProgram: (storage, helpers) => program(storage.root, helpers),
};
