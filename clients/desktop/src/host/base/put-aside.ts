// A file that cannot be read is no reason not to start. It stays beside the new one.
import { existsSync, renameSync } from 'node:fs';
import { basename } from 'node:path';

const MOST_BROKEN = 9;

/**
 * Never over one from before: it may hold what somebody still needs. Only on a disk that breaks
 * them again and again the last one is replaced. Gives back its name.
 */
export function putAside(file: string): string | undefined {
  let to = `${file}.broken`;
  for (let number = 2; existsSync(to) && number <= MOST_BROKEN; number += 1) to = `${file}.broken-${number}`;
  try {
    renameSync(file, to);
    return basename(to);
  } catch (error) {
    console.error('Not moved', error);
    return undefined;
  }
}
