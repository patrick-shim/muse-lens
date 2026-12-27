// A folder for the data of an app under test, which goes with everything the app puts beside it.
import { randomUUID } from 'node:crypto';
import { mkdtemp, readdir, rm } from 'node:fs/promises';
import { homedir, tmpdir } from 'node:os';
import { basename, dirname, join } from 'node:path';

export async function dataFolder() {
  // Not under /tmp: the storage refuses a folder that others can write to.
  const around = await mkdtemp(join(process.env.SCRAPPER_TEST_BASE ?? homedir(), '.scrapper-test-'));
  // The Windows engine keeps private files only under the app's own folder, or under a temporary
  // folder of exactly this name, which it creates itself with the access list it insists on.
  const data =
    process.platform === 'win32'
      ? join(tmpdir(), `scrapper-windows-qualification-${randomUUID()}`)
      : join(around, 'data');
  return {
    around,
    data,
    async remove() {
      // The first start puts a copy beside the data: `<folder>-before-<version>`.
      const made = (await readdir(dirname(data)).catch(() => [])).filter((name) => name.startsWith(basename(data)));
      for (const path of [...made.map((name) => join(dirname(data), name)), around])
        await rm(path, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
    },
  };
}
