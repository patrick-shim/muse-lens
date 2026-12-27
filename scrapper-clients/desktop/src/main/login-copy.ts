// macOS asks for the password of the computer whenever a changed app opens a key that an
// earlier version put into the keychain. Chromium keeps the key of its cookies there, so
// every update would wait for the owner. The app for the Mac therefore stores its cookies
// without that key, like its other private files. This takes the Instagram login of an
// earlier version along, once. macOS asks a last time then.
//
// The cookies are unlocked in their file, before Chromium opens it. The first way gave them
// to `session.cookies.set`, which never answered on a real Mac, and the app did not open.
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, renameSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';

type Row = { id: number; host_key: string; name: string; encrypted_value: Uint8Array };

/** What Chromium opens. */
const cookies = (partition: string) => [join(partition, 'Cookies'), join(partition, 'Network', 'Cookies')].find(existsSync);
/** The file as it was, while cookies are being taken along. A cut off move begins again from it. */
const locked = (partition: string) => join(partition, 'Cookies.locked');
/** The file as it was, after that. It is never deleted, and still needs the key. */
const earlier = (partition: string) => join(partition, 'Cookies.earlier');

function read<T>(file: string, use: (database: DatabaseSync) => T): T {
  const database = new DatabaseSync(file);
  try {
    return use(database);
  } finally {
    database.close();
  }
}

const needKey = (file: string) =>
  read(file, (database) => database.prepare('SELECT rowid AS id,host_key,name,encrypted_value FROM cookies WHERE length(encrypted_value)>0').all() as unknown as Row[]);

const signedIn = (file: string) =>
  read(file, (database) => database.prepare(`SELECT 1 FROM cookies WHERE name='sessionid' AND value<>'' LIMIT 1`).get() !== undefined);

/** All of the copy or nothing, also when the power goes. */
function copyWhole(from: string, to: string) {
  copyFileSync(from, `${to}.partial`);
  renameSync(`${to}.partial`, to);
}

/** Whether there are cookies that macOS may ask a password for. */
export function hasLockedLogin(partition: string): boolean {
  try {
    const file = cookies(partition);
    return existsSync(locked(partition)) || (file !== undefined && needKey(file).length > 0);
  } catch {
    return false;
  }
}

/** The value of a cookie. Nothing when it cannot be what Chromium wrote. */
function unlocked(row: Row, bound: boolean, decrypt: (value: Buffer) => string): string | undefined {
  const value = decrypt(Buffer.from(row.encrypted_value));
  if (!bound) return value;
  // In front lie 32 bytes that bind it to its host. As text they are damaged, but always
  // in the same way, and a value is plain ASCII.
  const host = createHash('sha256').update(row.host_key).digest().toString('utf8');
  return value.startsWith(host) ? value.slice(host.length) : undefined;
}

/**
 * To be called before the session of the partition is made. When the system gives no key,
 * `refused` decides whether to go on without the login, and false is given back otherwise.
 */
export async function takeLoginAlong(partition: string, decrypt: (value: Buffer) => string, refused: () => boolean | Promise<boolean>): Promise<boolean> {
  try {
    let file = cookies(partition);
    // An earlier move was cut off. Where Chromium has dropped the locked cookies since, they come back.
    if (existsSync(locked(partition)) && !(file && (needKey(file).length > 0 || signedIn(file)))) {
      file ??= join(partition, 'Cookies');
      rmSync(`${file}-journal`, { force: true });
      copyWhole(locked(partition), file);
    }
    if (!file) return true;
    const rows = needKey(file);
    if (rows.length) {
      const bound = read(file, (database) => (database.prepare(`SELECT CAST(value AS INTEGER) AS version FROM meta WHERE key='version'`).get() as { version: number }).version >= 24);
      const values = new Map<number, string>();
      let opened = 0;
      for (const row of rows) {
        try {
          const value = unlocked(row, bound, decrypt);
          opened++;
          if (value !== undefined) values.set(row.id, value);
        } catch (error: unknown) {
          console.error(`Cookie ${row.name} could not be read`, error);
          // Without the key every other one fails too, and each could ask the owner.
          if (!opened) break;
        }
      }
      if (!opened) {
        if (!(await refused())) return false;
        // Chromium begins a new file, and nobody is asked again.
        renameSync(file, earlier(partition));
        rmSync(`${file}-journal`, { force: true });
        rmSync(locked(partition), { force: true });
        return true;
      }
      if (!existsSync(locked(partition))) copyWhole(file, locked(partition));
      read(file, (database) => {
        database.exec('BEGIN IMMEDIATE');
        const take = database.prepare(`UPDATE cookies SET value=?,encrypted_value=x'' WHERE rowid=?`);
        const drop = database.prepare('DELETE FROM cookies WHERE rowid=?');
        for (const { id } of rows) {
          const value = values.get(id);
          if (value === undefined) drop.run(id);
          else take.run(value, id);
        }
        database.exec('COMMIT');
      });
    }
    if (existsSync(locked(partition))) renameSync(locked(partition), earlier(partition));
  } catch (error: unknown) {
    // The file is as it was. The app asks for a new login, and the next start tries again.
    console.error('The Instagram login of the earlier version could not be read', error);
  }
  return true;
}
