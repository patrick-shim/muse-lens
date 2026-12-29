import { existsSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';

/** The file names this app had on macOS before the present one. */
const FORMER = ['Scrapper.app'];
/** And the bundle ID of every version before 0.00.14. */
const FORMER_ID = 'kr.co.neostation.InstagramScrapper';

/**
 * The keychain names the key of the login after the app that made it: "Scrapper Safe Storage".
 * No other name opens the login of a version that still kept it there.
 */
export const FORMER_KEY_OWNER = 'Scrapper';

/**
 * The same app under its earlier name, beside this one. A new file name does not replace the
 * old file, and two apps for the same data only confuse. `identity` reads the bundle ID.
 */
export function formerApp(app: string, identity: (app: string) => string): string | undefined {
  return FORMER.filter((name) => name !== basename(app))
    .map((name) => join(dirname(app), name))
    .find((other) => existsSync(other) && [identity(app), FORMER_ID].includes(identity(other)));
}
