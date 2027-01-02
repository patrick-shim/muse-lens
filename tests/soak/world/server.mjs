// The real server in its container, and what a test may do to it.
import { execFile } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { readdir, readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { cpus } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { system } from './system.mjs';
import { until } from './waiting.mjs';
import { minuteIn, noonZone, zoneAt } from './zone.mjs';

const MARK = '/archive/.instagram-archive-id';
const run = promisify(execFile);
const script = fileURLToPath(new URL('server.sh', import.meta.url));

/** `room`: the archive has only so many MiB. `disk`: and it is a disk of its own, which can hang. `databaseRoom`: MiB of the database. `source`, `nextSource`: where the images come from, if not from this checkout. */
export async function startServer({ folder, name, image, port, profiles, muselens, room, disk, databaseRoom, source, nextImage, nextSource }) {
  const container = `${name}-server`;
  const docker = (...words) => run('docker', words, { maxBuffer: 1 << 26 }).then(({ stdout }) => stdout);
  const shell = (...words) => shellWith({}, ...words);
  /** Of the server that is made next: noon by its clock when the run starts, see zone.mjs. */
  let zone = noonZone();
  const shellWith = (more, ...words) => run(system.bash, [system.folder(script), ...words], { env: { ...system.shell, MUSELENS_TIME_ZONE: zone, ...(room && { ARCHIVE_MIB: String(room) }), ...(room && disk && { ARCHIVE_DISK: '1' }), ...(databaseRoom && { DATABASE_MIB: String(databaseRoom) }), ...(source && { SERVER_SOURCE: system.folder(source) }), ...more } });
  await shell('start', system.folder(folder), name, image, String(port), ...profiles);
  // With the rights of the NAS itself, and also while the server is off: so not in its container.
  const nas = (program, ...words) => docker('run', '--rm', '--user', '0', '--network', 'none', '--entrypoint', program,
    '--mount', room ? `type=volume,src=${name}-archive,dst=/archive` : `type=volume,src=${name},dst=/archive,volume-subpath=archive`, '-w', '/archive', image, ...words);
  const mark = (...words) => nas('mv', ...words);
  // While it is off, or the copy would not be whole.
  const copied = async (command) => {
    await server.stop();
    await docker('stop', '--time', '30', name);
    await docker('run', '--rm', '--network', 'none', '--volumes-from', name, '--entrypoint', '/bin/sh', 'postgres:18.4-bookworm', '-c', command);
    await server.power.back();
  };
  /** What runs now: after an update it is the next version, also with other settings. */
  let now = { image, source };
  const server = {
    address: `http://127.0.0.1:${port}`,
    /** It ended in the middle of its work once. What it was writing stays for a day. */
    wasCut: false,
    /** The next version takes its place, as an update does it. Only with `--next-image`. */
    async update() {
      const step = nextSource && now.source !== nextSource;
      await shellWith(step ? { NEXT_SOURCE: system.folder(nextSource) } : {}, 'replace', system.folder(folder), name, nextImage ?? image);
      now = { image: nextImage ?? image, source: nextSource ?? source };
      await server.ready();
    },
    /** The same one with other settings, until the next `with` or `update`. */
    async with(...settings) { await shell('replace', system.folder(folder), name, now.image, ...settings); await server.ready(); },
    /** Minutes since midnight by the clock of the server. */
    minute: (at) => minuteIn(zone, at),
    /** A long run passes the night. Once its server's clock is before 11 or at `latest` o'clock or
     *  later, another one takes its place, for which it is noon again. Only between two scenarios,
     *  or at the beginning of one. */
    async noon(latest = 17) {
      const hour = Math.floor(server.minute() / 60);
      if (hour >= 11 && hour < latest) return;
      zone = noonZone();
      await server.with();
    },
    /** Another one takes its place, for which it is this hour. */
    async hour(hour) {
      zone = zoneAt(hour);
      await server.with();
    },
    /** What is in the archive, by path: the SHA-256 of each file. */
    async files() {
      const said = await docker('exec', '-w', '/archive', container, 'find', '.', '-type', 'f', '-exec', 'sha256sum', '-z', '{}', '+');
      return new Map(said.split('\0').filter(Boolean).map((line) => [line.slice(68), line.slice(0, 64)]));
    },
    /** `muselens server …`: everything it said, one answer in each line. */
    answers: async (...words) => {
      const { stdout } = await run(muselens, ['server', '--json', '--address', server.address, '--username', 'soak', '--password-file', join(folder, 'private', 'admin'), ...words], { maxBuffer: 1 << 26 })
        .catch((error) => { throw new Error(`muselens server ${words.join(' ')}: ${error.stdout || error.stderr || error.message}`); });
      return stdout.trim().split('\n').map((line) => JSON.parse(line));
    },
    /** What a browser gets, through the gateway before the server. */
    page: (path) => fetch(`${server.address}${path}`),
    /** Its last answer. */
    ask: async (...words) => (await server.answers(...words)).at(-1),
    async ready() {
      await until('the server', 120, () => server.ask('health').then(() => true, async () => {
        if ((await docker('inspect', '--format', '{{.State.Status}}', container)).trim() === 'exited') throw new Error('the server ended by itself');
        return false;
      }));
      // It works without its key too, and nothing else here would tell that nothing is encrypted.
      if (await server.told('server_key_unusable')) throw new Error('the server has no key to encrypt with');
    },
    /** The rules that a new server begins with, put into use as its owner does, and the speed with the
     *  highest limits, so that a scenario waits only for what it is about. */
    async rules() {
      const file = join(folder, 'rules.json');
      writeFileSync(file, JSON.stringify(await server.ask('config', 'show')));
      const { revision_no } = await server.ask('config', 'create', file, '--note', 'soak');
      await server.ask('config', 'activate', String(revision_no));
      await server.ask('speed', 'fast');
    },
    /** Ends it in the middle of everything, as a power cut does, and starts it again after `seconds`. */
    async kill() { server.wasCut = true; await docker('kill', container); },
    async stop() { await docker('stop', '--time', '30', container); },
    switchOn: () => docker('start', container),
    /** Another program answers at its address with a web page, until the function that this gives is called. */
    async behindPortal(status) {
      await server.stop();
      const portal = createServer((_, answer) => answer.writeHead(status, { 'content-type': 'text/html', ...(status === 302 && { location: 'http://wifi.example.com/' }) }).end('<h1>Wi-Fi</h1>'));
      await new Promise((done, failed) => portal.once('error', failed).listen(port, '127.0.0.1', done));
      return async () => {
        portal.closeAllConnections();
        await new Promise((done) => portal.close(done));
        await server.start();
      };
    },
    async start() { await server.switchOn(); await server.ready(); },
    database: {
      /** It gives no answer any more, and answers again. */
      hang: () => docker('pause', name),
      goOn: () => docker('unpause', name),
      /** It gets this part of one processor, so that every answer takes long. 0 gives all of them back. */
      slow: (part) => docker('update', '--cpus', String(part || cpus().length), name),
      kill: () => docker('kill', name),
      switchOn: () => docker('start', name),
      async start() { await server.database.switchOn(); await server.ready(); },
      /** A backup of everything in it, and later that same state again, as after a restore. */
      save: () => copied('rm -rf /var/lib/postgresql/saved && cp -a /var/lib/postgresql/18 /var/lib/postgresql/saved'),
      goBack: () => copied('rm -rf /var/lib/postgresql/18 && mv /var/lib/postgresql/saved /var/lib/postgresql/18'),
      /** Something else takes the last of its disk. */
      async fill() {
        await docker('exec', `${name}-disk`, 'sh', '-c', 'cat /dev/zero > /var/lib/postgresql/movie.mkv; test -s /var/lib/postgresql/movie.mkv');
      },
      /** Its log needs more room and finds none. A database ends then, and cannot start. */
      async useUpLog() {
        await docker('exec', name, 'psql', '-XqAt', '-U', 'postgres', '-c', "SELECT pg_logical_emit_message(false,'full',repeat('x',1<<20)) FROM generate_series(1,100)").catch(() => undefined);
      },
      /** There is room again. A database that ended meanwhile is switched on by its owner. */
      async empty() {
        await docker('exec', `${name}-disk`, 'rm', '-f', '/var/lib/postgresql/movie.mkv');
        const running = async () => (await docker('inspect', '--format', '{{.State.Running}}', name)).trim() === 'true';
        const ended = !(await running());
        if (ended) await server.database.switchOn();
        return ended;
      },
      /** It answers, and refuses every change, as when its disk is full or it was just restored. */
      async readOnly(on) {
        const psql = ['exec', name, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres'];
        await docker(...psql, '-c', 'SET default_transaction_read_only=off', '-c', `ALTER SYSTEM SET default_transaction_read_only=${on ? 'on' : 'off'}`, '-c', 'SELECT pg_reload_conf()');
      },
    },
    /**
     * As if so many hours went by since the last action on Instagram: a rest of hours is over. The
     * only change that a test makes to the database, because no request can do it. After a 429 the
     * login goes up to eight times slower for days with work; `calm` says that these went by too.
     */
    async restedFor(hours, calm = false) {
      // All at once and under the lock of the server. Asked in between, it would find records that differ,
      // and count again what had gone by.
      await docker('exec', name, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', 'muselens_db', '-1', '-c', `
        CREATE FUNCTION pg_temp.earlier(value jsonb) RETURNS jsonb LANGUAGE plpgsql AS $$ BEGIN RETURN CASE jsonb_typeof(value)
          WHEN 'number' THEN CASE WHEN value::numeric > 1e9 THEN to_jsonb(value::numeric - ${hours * 3600}) ELSE value END
          WHEN 'array' THEN (SELECT coalesce(jsonb_agg(pg_temp.earlier(one) ORDER BY at), '[]') FROM jsonb_array_elements(value) WITH ORDINALITY t(one, at))
          WHEN 'object' THEN (SELECT coalesce(jsonb_object_agg(key, pg_temp.earlier(inside)), '{}') FROM jsonb_each(value) t(key, inside))
          ELSE value END; END $$;
        CREATE FUNCTION pg_temp.calm(pace jsonb) RETURNS jsonb LANGUAGE sql AS $$
          SELECT CASE WHEN ${calm} AND (pace->>'factor')::int > 1 THEN pace || '{"factor":1,"floor":1}' ELSE pace END $$;
        DO $$ BEGIN PERFORM pg_advisory_xact_lock(hashtextextended('pace',4)); END $$;
        UPDATE library.settings SET document = CASE category WHEN 'pace' THEN pg_temp.calm(pg_temp.earlier(document))
            WHEN 'pace_together' THEN jsonb_set(pg_temp.earlier(document), '{pace}', pg_temp.calm(pg_temp.earlier(document->'pace')))
            ELSE pg_temp.earlier(document) END
          WHERE category IN ('pace','pace_lists','pace_together') AND active`);
    },
    /** The computer of the server and the database loses its power, and is switched on again. */
    power: {
      async cut() { server.wasCut = true; await docker('kill', container, name); },
      async back() { await docker('start', name); await docker('start', container); await server.ready(); },
    },
    /** As if the app had given up the work of this account for good. Only while the app is closed. */
    async gaveUp(account) {
      await docker('exec', name, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', 'muselens_db', '-c',
        `WITH job AS (UPDATE library.jobs j SET state='failed', finished_at=clock_timestamp(), last_error_type='Conflict' FROM library.profiles r
           WHERE r.id=j.profile_id AND r.username='${account}' AND j.state IN ('queued','leased','running') RETURNING j.id)
         UPDATE library.job_runs SET state='failed', finished_at=clock_timestamp(), error_type='Conflict' FROM job WHERE job_id=job.id AND state IN ('leased','running')`);
    },
    /** As an older app left a post: the record of one slide has the name of the photo of another one. */
    async renamed(code, slide, other) {
      await docker('exec', name, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', 'muselens_db', '-c',
        `UPDATE library.post_photos s SET source_path=n.source_path FROM library.posts o, library.post_photos n
           WHERE o.shortcode='${code}' AND s.post_id=o.id AND n.post_id=o.id AND s.slide_index=${slide} AND n.slide_index=${other}`);
    },
    /** The day comes on which every computer collects from its chosen profiles. Only while the apps are closed. */
    async chosenDayComes() {
      await docker('exec', name, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', 'muselens_db', '-c',
        `UPDATE library.settings SET document=(SELECT jsonb_object_agg(key, value || jsonb_build_object('due', extract(epoch FROM clock_timestamp())::bigint)) FROM jsonb_each(document))
           WHERE category='chosen' AND name='plans' AND active`);
    },
    /** The posts that a day may have at the owner's speed. */
    async aDay() {
      const { offers, speed } = await server.ask('speed');
      return offers.find((offer) => offer.speed === speed).posts_a_day;
    },
    /** As if the owner's login had opened so many posts just now or so many hours ago, also right
     *  after hours that passed at once. Only while the app is closed. */
    async opened(posts, hours = 0) {
      await docker('exec', name, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', 'muselens_db', '-c',
        [['pace', '{actions}'], ['pace_together', '{pace,actions}']].map(([category, at]) =>
          `UPDATE library.settings SET document=jsonb_set(document, '${at}', (document#>'${at}') || jsonb_build_array(jsonb_build_array(extract(epoch FROM clock_timestamp())::bigint - ${hours * 3600}, ${posts}))) WHERE category='${category}' AND active`).join(';'));
    },
    /** As if each computer that asked before had opened so many posts since its last long rest. */
    async sinceTheRest(posts) {
      await docker('exec', name, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', 'muselens_db', '-c',
        `DO $$ BEGIN PERFORM pg_advisory_xact_lock(hashtextextended('pace',4)); END $$;
         UPDATE library.settings SET document=jsonb_set(document, '{slices}', (SELECT jsonb_object_agg(id, jsonb_build_object('opened', ${posts}, 'last', extract(epoch FROM clock_timestamp())::bigint, 'until', null)) FROM jsonb_object_keys(document#>'{pace,computers}') id)) WHERE category='pace_together' AND active`);
    },
    /** As if the computer with this name had neither asked nor worked for so many days. Only while it is off. */
    async silentFor(label, days) {
      const at = `clock_timestamp() - interval '${days} days'`;
      const id = `(SELECT id FROM library.clients WHERE kind='desktop' AND name='${label}')`;
      const told = (record, path) => `UPDATE library.settings SET document=jsonb_set(document, ARRAY[${path}], to_jsonb(floor(extract(epoch FROM ${at}))::bigint), false) WHERE category='chosen' AND name='${record}';`;
      await docker('exec', name, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', 'muselens_db', '-c',
        `${told('rota', `'computers', ${id}::text, 'asked'`)} ${told('picks', `${id}::text, 'at'`)}
         UPDATE library.job_runs SET started_at=least(started_at, ${at}), last_heartbeat_at=least(last_heartbeat_at, ${at}), lease_expires_at=least(lease_expires_at, ${at}) WHERE agent_id=${id}`);
    },
    /** As if the only lists that the login read lately were so many, so many hours ago. */
    async listsRead(lists, hours) {
      const at = `(extract(epoch FROM clock_timestamp())::bigint - ${hours * 3600})`;
      const read = lists ? `jsonb_build_array(jsonb_build_array(${at}, ${lists}))` : "'[]'::jsonb";
      await docker('exec', name, 'psql', '-XqAt', '-v', 'ON_ERROR_STOP=1', '-U', 'postgres', '-d', 'muselens_db', '-c',
        `DO $$ BEGIN PERFORM pg_advisory_xact_lock(hashtextextended('pace',4)); END $$;
         UPDATE library.settings SET document=${read} WHERE category='pace_lists' AND active; UPDATE library.settings SET document=jsonb_set(document, '{lists}', ${read}) WHERE category='pace_together' AND active`);
    },
    /** The place of the archive no longer proves to be it, as when the NAS is not mounted. */
    storage: {
      leave: () => mark(MARK, `${MARK}.away`),
      comeBack: () => mark(`${MARK}.away`, MARK),
      /** Something else of the owner takes all of its room, and goes again. Only with `room`. */
      async fill() { await nas('dd', 'if=/dev/zero', 'of=/archive/movie.mkv', 'bs=1M').catch(() => undefined); },
      empty: () => nas('rm', '/archive/movie.mkv'),
      /** It can be read, and whatever is written there waits. It goes on later. Only with `disk`. */
      hang: () => docker('exec', `${name}-archive`, 'fsfreeze', '--freeze', '/archive'),
      goOn: () => docker('exec', `${name}-archive`, 'fsfreeze', '--unfreeze', '/archive'),
    },
    /** What the owner does in the archive by hand, with the programs of the NAS and not with the server. */
    byHand: nas,
    /** One value or many rows straight from the database: tests look there, they never change it. */
    rows: async (query) =>
      JSON.parse(
        (await docker('exec', name, 'psql', '-XqAt', '-U', 'postgres', '-d', 'muselens_db', '-c',
          `SET default_transaction_read_only=on; SET search_path=library,pg_catalog; SELECT coalesce(json_agg(t),'[]') FROM (${query}) t`)).trim(),
      ),
    /** Photos that the server does not try any more. */
    givenUp: () => server.rows("SELECT kind, state, count(*) AS tasks FROM processing_tasks WHERE kind IN ('verify','publish') AND state IN ('failed','quarantined') GROUP BY 1, 2"),
    output: () => run('docker', ['logs', '--tail', '60', container], { maxBuffer: 1 << 26 }).then(({ stdout, stderr }) => stdout + stderr),
    /** Whether the server wrote this code down at any time, not only in its last lines. */
    told: (code) => run('docker', ['logs', container], { maxBuffer: 256 * 1024 * 1024 }).then(({ stdout, stderr }) => (stdout + stderr).includes(code)),
    /** Every line that the programs of the server wrote, with those that it took from the apps. */
    lines: async () => {
      const { stdout } = await run('docker', ['logs', container], { maxBuffer: 256 * 1024 * 1024 });
      return stdout.split('\n').filter((line) => line.startsWith('{')).map((line) => JSON.parse(line));
    },
    /** All that its programs wrote, whole, with what is no line of the log. */
    said: () => run('docker', ['logs', container], { maxBuffer: 256 * 1024 * 1024 }).then(({ stdout, stderr }) => stdout + stderr),
    /** Whatever a scenario that failed left off, hanging, slow or read-only is as it should be. */
    async mend() {
      const not = () => undefined;
      await server.database.goOn().catch(not);
      await docker('start', name);
      await server.database.slow(0);
      await until('the database', 120, () => server.database.readOnly(false).then(() => true, not), 1_000);
      await server.storage.comeBack().catch(not);
      await docker('start', container);
      await server.ready();
      await server.ask('maintenance', 'start', '--wait', '--timeout', '300');
    },
    /** What it says of itself: its version and build. */
    version: async () => { const { version, build } = await (await server.page('/healthz')).json(); return { version, build }; },
    /** What the server and the database hold now. Memory is what each program has for itself, without what they share or only read from files. */
    async holds() {
      // As the user of these programs: the root of a container without rights may not look at them.
      const inside = async (where, user, ...folders) => {
        const said = await docker('exec', ...user, where, 'sh', '-c',
          `cat /proc/[0-9]*/status 2>/dev/null | awk '/^RssAnon/ { sum += $2 } END { print sum + 0 }'; ls /proc/[0-9]*/fd 2>/dev/null | grep -c '^[0-9]'; ${folders.map((folder) => `du -sk ${folder} | cut -f1; `).join('')}`);
        const [memory, files, ...sizes] = said.trim().split('\n').map(Number);
        return { memory: Math.round(memory / 1024), files, sizes: sizes.map((kib) => Math.round(kib / 1024)) };
      };
      const one = await inside(container, [], '/archive', '/archive/.instagram-tmp', '/var/lib/muselens/staging', '/var/lib/muselens/staging/logs');
      const base = await inside(name, ['--user', 'postgres']);
      const [{ size, connections, wal }] = await server.rows(`SELECT (pg_database_size(current_database())/1048576.0)::numeric(12,1)::float8 AS size,
        (SELECT count(*)::int FROM pg_stat_activity WHERE backend_type='client backend') AS connections, (SELECT (sum(w.size)/1048576)::int FROM pg_ls_waldir() w) AS wal`);
      const [archive, coming, staging, logs = 0] = one.sizes;
      return { server: one.memory, serverFiles: one.files, database: base.memory, databaseDisk: size, connections, wal, archive, waiting: coming + staging - logs };
    },
    /** The passwords and keys that it was started with. */
    async secrets() {
      const files = await readdir(join(folder, 'private'), { recursive: true, withFileTypes: true });
      const texts = await Promise.all(files.filter((file) => file.isFile()).map((file) => readFile(join(file.parentPath, file.name), 'utf8')));
      return texts.flatMap((text) => text.split(/\s+/)).filter((text) => text.length >= 12);
    },
    remove: () => shell('remove', name),
  };
  return server;
}
