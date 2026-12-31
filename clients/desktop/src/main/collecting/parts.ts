import type { AppSettings } from '../server/app-settings';
import type { Collections } from '../photos/collections';
import type { Ask } from '../server/directory';
import type { Dropped } from '../photos/dropped';
import type { FaceFiles } from '../photos/face-files';
import type { Judged } from '../photos/judged';
import type { CentralLog } from '../logs/central';
import type { Own } from '../base/own';
import type { PhotoTrial } from '../photos/photo-trial';
import type { Pictures } from '../photos/pictures';
import type { AskServer } from '../server/server-routes';
import type { Updater } from '../upkeep/updater';
import type { AskVersion } from '../server/versions';
import type { Command, CommandAnswer, ProfileAnswer, ServerScreen } from '../../shared/view';

/** What the backend works with beside the host. All of it can be left out. */
export type Parts = {
  updater?: Updater | undefined;
  /** Asks the server about profiles, and about the whole library. */
  ask?: Ask;
  askLibrary?: AskServer;
  askVersion?: AskVersion;
  pictures?: Pictures;
  faces?: FaceFiles;
  judged?: Judged;
  dropped?: Dropped;
  trial?: PhotoTrial;
  settings?: AppSettings;
  own?: Own;
  collections?: Collections;
  /** Opens a screen of the server. Gives back the answer that there is instead of one. */
  openServer?: (screen: ServerScreen) => Promise<ProfileAnswer | undefined>;
  /** Whether this computer has any network. */
  network?: () => boolean;
  /** Whether the window is there to be looked at. */
  seen?: () => boolean;
  /** Makes the report of `muselens app report` and shows where it lies. */
  report?: () => Promise<boolean>;
  /** Carries out what this computer is asked for from elsewhere, and writes down that it came from there. */
  ordered?: (command: Command) => Promise<CommandAnswer>;
  /** What goes into the log of the server. */
  logs?: Pick<CentralLog, 'view'>;
  /** Whether its disk has room for the work. */
  room?: () => Promise<boolean>;
  /** The updater ended the app and started it again. */
  renewed?: boolean;
};
