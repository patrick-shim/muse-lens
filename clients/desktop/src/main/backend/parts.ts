import type { AppSettings } from '../app-settings';
import type { Collections } from '../collections';
import type { Ask } from '../directory';
import type { Dropped } from '../dropped';
import type { Judged } from '../judged';
import type { CentralLog } from '../logs/central';
import type { Own } from '../own';
import type { PhotoTrial } from '../photo-trial';
import type { Pictures } from '../pictures';
import type { AskServer } from '../server-routes';
import type { Updater } from '../updater';
import type { AskVersion } from '../versions';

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
