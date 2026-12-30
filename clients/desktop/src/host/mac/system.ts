import { execFile } from 'node:child_process';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { captionCommand, CaptionComputers } from '../captions/desk';
import { CaptionFolder } from '../captions/program';
import { macProgram } from '../base/programs';
import type { HostSystem } from '../base/system';
import { files } from './files';

/** By this name launchd knows the program that writes captions. The engine tells it (`caption_home.rs`). */
const LABEL = 'kr.co.neostation.MuseLens.captions';
const name = macProgram('captions');

/** launchd knows only the program of the installed app. A test with a folder of its own must not start that one. */
const installed = (root: string) => dirname(root) === join(homedir(), 'Library', 'Application Support');

/** Starts the program that launchd knows, unless it runs already. */
const kickstart = (root: string) => {
  const job = `gui/${process.getuid?.() ?? 0}/${LABEL}`;
  if (installed(root)) execFile('/bin/launchctl', ['kickstart', job], () => undefined);
};
const program = (root: string, helpers: string) =>
  new CaptionFolder(join(root, 'Captions'), helpers, { ours: name, kept: name }, () => kickstart(root));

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
