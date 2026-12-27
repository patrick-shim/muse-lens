import { homedir } from 'node:os';
import { join } from 'node:path';
import { MacCaptions } from '../mac-captions';
import { macProgram } from '../programs';
import type { HostSystem } from '../system';
import { captionCommand, MacCaptionDesk } from './captions';
import { earlierSettings, files } from './files';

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
  earlierSettings,
  captionCommand,
  captionDesk: (needs) => new MacCaptionDesk(needs),
  captionProgram: (storage, helpers) => new MacCaptions(join(storage.root, 'Captions'), helpers),
};
