import type { AppSettings } from '../server/app-settings';
import type { Collections } from '../photos/collections';
import type { Ask } from '../server/directory';
import type { Dropped } from '../photos/dropped';
import type { Judged } from '../photos/judged';
import type { CentralLog } from '../logs/central';
import type { Own } from '../base/own';
import type { PhotoTrial } from '../photos/photo-trial';
import type { Pictures } from '../photos/pictures';
import type { AskServer } from '../server/server-routes';
import type { Updater } from '../upkeep/updater';
import type { AskVersion } from '../server/versions';

/** What the backend works with beside the host. All of it can be left out. */
export type Parts = {
  updater?: Updater | undefined;
  /** Asks the server about profiles, and about the whole library. */
  ask?: Ask;
  askLibrary?: AskServer;
  askVersion?: AskVersion;
  pictures?: Pictures;
  judged?: Judged;
  dropped?: Dropped;
  trial?: PhotoTrial;
  settings?: AppSettings;
  own?: Own;
  collections?: Collections;
  /** Whether this computer has any network. */
  network?: () => boolean;
  /** Makes the report of `muselens app report` and shows where it lies. */
  report?: () => Promise<boolean>;
  /** What goes into the log of the server. */
  logs?: Pick<CentralLog, 'view'>;
  /** Whether its disk has room for the work. */
  room?: () => Promise<boolean>;
};
