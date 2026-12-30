// What the app, the server and the database hold after a turn. A part that cannot be asked just now is left out.
import { readdir, stat } from 'node:fs/promises';
import { statfsSync } from 'node:fs';
import { join } from 'node:path';

/** What the browser keeps to be quick. It has its own ceiling. */
const CACHE = /Cache|Service Worker/;

async function size(folder) {
  let sum = 0;
  for (const entry of await readdir(folder, { withFileTypes: true }).catch(() => [])) {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) sum += CACHE.test(entry.name) ? 0 : await size(path);
    else if (entry.isFile()) sum += await stat(path).then((one) => one.size, () => 0);
  }
  return sum;
}
const MiB = (bytes) => Math.round((bytes / 1024 / 1024) * 10) / 10;

/** `open`: the app was started so that it can be looked into. */
export async function look({ app, server }, open) {
  const not = () => undefined;
  const [held, appMemory, appFiles, inside, data] = await Promise.all([
    server.holds().catch(not), app.memory().catch(not), app.files().catch(not), open ? app.inside().catch(not) : undefined, size(app.data),
  ]);
  const disk = statfsSync(app.data);
  return { ...held, appMemory: appMemory || undefined, appFiles, appData: MiB(data), heapMain: inside?.main?.heap, heapScreen: inside?.screen?.heap, free: Math.round((disk.bavail * disk.bsize) / 1024 ** 3) };
}
