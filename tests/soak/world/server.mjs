// The real server in its container, and what a test may do to it.
import { execFile } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { system } from './system.mjs';
import { until } from './waiting.mjs';

const MARK = '/archive/.instagram-archive-id';
const run = promisify(execFile);
const script = fileURLToPath(new URL('server.sh', import.meta.url));

export async function startServer({ folder, name, image, port, profiles, muselens }) {
  const container = `${name}-server`;
  const docker = (...words) => run('docker', words, { maxBuffer: 1 << 26 }).then(({ stdout }) => stdout);
  const shell = (...words) => run(system.bash, [system.folder(script), ...words], { env: system.shell });
  await shell('start', system.folder(folder), name, image, String(port), ...profiles);
  const server = {
    /** What is in the archive, by path: the SHA-256 of each file. */
    async files() {
      const said = await docker('exec', '-w', '/archive', container, 'find', '.', '-type', 'f', '-exec', 'sha256sum', '-z', '{}', '+');
      return new Map(said.split('\0').filter(Boolean).map((line) => [line.slice(68), line.slice(0, 64)]));
    },
    /** `muselens server …`: everything it said, one answer in each line. */
    answers: async (...words) => {
      const { stdout } = await run(muselens, ['server', '--json', '--address', `http://127.0.0.1:${port}`, '--username', 'soak', '--password-file', join(folder, 'private', 'admin'), ...words], { maxBuffer: 1 << 26 });
      return stdout.trim().split('\n').map((line) => JSON.parse(line));
    },
    /** Its last answer. */
    ask: async (...words) => (await server.answers(...words)).at(-1),
    ready: () => until('the server', 120, () => server.ask('health').then(() => true, async () => {
      if ((await docker('inspect', '--format', '{{.State.Status}}', container)).trim() === 'exited') throw new Error('the server ended by itself');
      return false;
    })),
    /** The rules that a new server begins with, put into use as its owner does. */
    async rules() {
      const file = join(folder, 'rules.json');
      writeFileSync(file, JSON.stringify(await server.ask('config', 'show')));
      const { revision_no } = await server.ask('config', 'create', file, '--note', 'soak');
      await server.ask('config', 'activate', String(revision_no));
    },
    /** Ends it in the middle of everything, as a power cut does, and starts it again after `seconds`. */
    async kill() { await docker('kill', container); },
    async stop() { await docker('stop', '--time', '30', container); },
    async start() { await docker('start', container); await server.ready(); },
    database: {
      /** It gives no answer any more, and answers again. */
      hang: () => docker('pause', name),
      goOn: () => docker('unpause', name),
      kill: () => docker('kill', name),
      async start() { await docker('start', name); await server.ready(); },
    },
    /**
     * As if so many hours went by since the last action on Instagram: a rest of hours is over. The
     * only change that a test makes to the database, because no request can do it.
     */
    async restedFor(hours) {
      const earlier = (value) =>
        typeof value === 'number' && value > 1e9 ? value - hours * 3600
        : Array.isArray(value) ? value.map(earlier)
        : value && typeof value === 'object' ? Object.fromEntries(Object.entries(value).map(([key, inside]) => [key, earlier(inside)]))
        : value;
      for (const { id, document } of await server.rows("SELECT id, document FROM settings WHERE category='pace' AND active"))
        await docker('exec', name, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', 'muselens_db', '-c',
          `UPDATE library.settings SET document='${JSON.stringify(earlier(document))}' WHERE id=${id}`);
    },
    /** The place of the archive no longer proves to be it, as when the NAS is not mounted. */
    storage: {
      leave: () => docker('exec', container, 'mv', MARK, `${MARK}.away`),
      comeBack: () => docker('exec', container, 'mv', `${MARK}.away`, MARK),
    },
    /** One value or many rows straight from the database: tests look there, they never change it. */
    rows: async (query) =>
      JSON.parse(
        (await docker('exec', name, 'psql', '-XqAt', '-U', 'postgres', '-d', 'muselens_db', '-c',
          `SET default_transaction_read_only=on; SET search_path=library,pg_catalog; SELECT coalesce(json_agg(t),'[]') FROM (${query}) t`)).trim(),
      ),
    output: () => run('docker', ['logs', '--tail', '60', container]).then(({ stdout, stderr }) => stdout + stderr),
    remove: () => shell('remove', name),
  };
  return server;
}
