// Whether the disk of this computer has room for the work again, after it was full.
import { statfs } from 'node:fs/promises';

/** What a few posts and the notes of the app need, and what keeps it from ending at once again. */
const ENOUGH = 512 * 1024 ** 2;

export async function hasRoom(folder: string, enough = ENOUGH): Promise<boolean> {
  try {
    const { bavail, bsize } = await statfs(folder);
    return bavail * bsize >= enough;
  } catch {
    // Not every disk tells. Then the work itself finds out.
    return true;
  }
}
