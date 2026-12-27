import { existsSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';

/** The file names this app had on macOS before the present one. */
const FORMER = ['Scrapper.app'];

/**
 * The same app under its earlier name, beside this one. A new file name does not replace the
 * old file, and two apps for the same data only confuse. `identity` reads the bundle ID.
 */
export function formerApp(app: string, identity: (app: string) => string): string | undefined {
  return FORMER.filter((name) => name !== basename(app))
    .map((name) => join(dirname(app), name))
    .find((other) => existsSync(other) && identity(other) === identity(app));
}
