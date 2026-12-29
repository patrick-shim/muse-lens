// Every profile of the restored database, one after another, with the real app. run.sh starts it in a closed network.
import { execFile } from 'node:child_process';
import { existsSync, appendFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { App } from '../soak/world/app.mjs';
import { sleep, until } from '../soak/world/waiting.mjs';
import { Instagram } from './site.mjs';
const run = promisify(execFile);
const { DB_HOST, SHARD, SHARDS, ONLY, MINUTES = '10' } = process.env;
const P = '/private', OUT = `/out/${SHARD}.jsonl`;
const env = { ...process.env, PGPASSWORD: readFileSync(`${P}/super`, 'utf8').trim(), PGSSLMODE: 'require' };
const sql = async (text) => (await run('psql', ['-XqAt', '-v', 'ON_ERROR_STOP=1', '-h', DB_HOST, '-U', 'postgres', '-d', 'muselens_db', '-c', text], { env, maxBuffer: 1 << 28 })).stdout.trim();
const rows = async (query) => JSON.parse(await sql(`SET search_path=library,pg_catalog; SELECT coalesce(json_agg(t),'[]') FROM (${query}) t`));
const muselens = '/src/server/target/debug/muselens';
const server = { ask: async (...words) => {
  const { stdout } = await run(muselens, ['server', '--json', '--address', 'http://127.0.0.1:8080', '--username', 'soak', '--password-file', `${P}/admin`, ...words], { maxBuffer: 1 << 26 }).catch((error) => { throw new Error(`muselens server ${words[0]}: ${error.stdout || error.stderr || error.message}`); });
  return JSON.parse(stdout.trim().split('\n').at(-1));
} };
// The same seed chooses the same profiles and moments again.
let dice = (Number(process.env.SEED ?? 1) * 1000 + Number(SHARD)) >>> 0;
const chance = () => { dice = (dice + 0x6d2b79f5) >>> 0; let t = Math.imul(dice ^ (dice >>> 15), 1 | dice); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const say = (row) => { appendFileSync(OUT, `${JSON.stringify(row)}\n`); console.log(JSON.stringify(row)); };
async function rested() {
  const earlier = (v) => (typeof v === 'number' && v > 1e9 ? v - 25 * 3600 : Array.isArray(v) ? v.map(earlier) : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).map(([k, i]) => [k, earlier(i)])) : v);
  for (const { id, document } of await rows("SELECT id, document FROM settings WHERE category IN ('pace','pace_lists','pace_together') AND active")) {
    const then = earlier(document);
    for (const pace of [then, then.pace]) if (pace?.factor > 1) Object.assign(pace, { factor: 1, floor: 1 });
    await sql(`UPDATE library.settings SET document='${JSON.stringify(then)}' WHERE id=${id}`);
  }
}
const LETTERS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';
const born = (code) => Number(([...code].reduce((n, c) => n * 64n + BigInt(LETTERS.indexOf(c)), 0n) >> 23n) + 1314220021721n);
async function seed(site, { id, username }) {
  const posts = await rows(`SELECT o.shortcode AS code, o.published_at_utc AS at, o.expected_assets AS n,
     (SELECT json_agg(json_build_object('i',s.slide_index,'kind',s.kind,'host',s.source_host,'path',s.source_path,'seen',s.detection_result) ORDER BY s.slide_index) FROM post_photos s WHERE s.post_id=o.id) AS slides
     FROM posts o WHERE o.profile_id=${id}`);
  const made = posts.map(({ code, at, n, slides }) => {
    const known = new Map((slides ?? []).map((s) => [s.i, s]));
    const first = known.has(0) ? 0 : 1;
    const many = Math.max(1, n ?? 0, ...[...known.keys()].map((i) => i - first + 1));
    const photos = Array.from({ length: slides ? many : 2 }, (_, k) => {
      const s = known.get(k + first);
      const path = s?.path && /cdninstagram\.com$/.test(s.host ?? '') && !/\.mp4/.test(s.path) ? s.path : undefined;
      const kind = s?.kind === 'video' ? 'video' : s?.seen === 'no_human' ? 'none' : 'person';
      return { id: path ? `k${createHash('sha256').update(path).digest('hex').slice(0, 20)}` : `${code}_${k + 1}`, kind, ...(path && kind !== 'video' && { host: "scontent.cdninstagram.com", path }) };
    });
    return { code, caption: 'x', ms: at ? Date.parse(at) : born(code), photos };
  }).sort((a, b) => b.ms - a.ms);
  for (let i = 1; i < made.length; i++) made[i].ms = Math.min(made[i].ms, made[i - 1].ms - 1000);
  site.seed(username, made.map(({ ms, ...post }) => ({ ...post, time: new Date(ms).toISOString() })));
  site.publish(username, ['person'], Date.now() - 7_200_000);
  site.publish(username, ['person', 'none'], Date.now() - 3_600_000);
  return posts.length;
}
const around = mkdtempSync(join(homedir(), 'profiles-'));
mkdirSync(join(around, 'site'), { mode: 0o700 });
const port = Number(process.env.MUSELENS_SOAK_SITE_PORT ?? 18443);
const site = await Instagram.start({ folder: join(around, 'site'), port });
await until('the server', 180, () => server.ask('health').then(() => true, () => false));
const profiles = (await rows('SELECT id, username, row_number() OVER (ORDER BY id) AS no FROM profiles ORDER BY id'))
  .filter(({ id, no }) => (ONLY ? ONLY.split(',').findIndex((one) => Number(one) === id) % Number(SHARDS) === Number(SHARD) && ONLY.split(',').map(Number).includes(id) : no % Number(SHARDS) === Number(SHARD)));
const app = new App({ around, data: join(around, 'data'), clients: '/src/clients', engine: '/src/clients/engine/target/debug/muselens-engine', muselens, authority: site.authority, trusted: site.trusted, sitePort: port });
for (const profile of profiles) profile.known = await seed(site, profile);
await app.start();
await app.connect(server, 'All');
// The copy believes that this app is the one that worked on all of it.
await app.quit();
const [{ old, now }] = await rows("SELECT (SELECT agent_id FROM campaigns WHERE state='open' GROUP BY 1 ORDER BY count(*) DESC LIMIT 1) AS old, (SELECT id FROM clients WHERE kind='desktop' ORDER BY created_at DESC LIMIT 1) AS now");
await sql(`BEGIN; SET LOCAL session_replication_role=replica; ${['campaigns', 'job_runs', 'receipts'].map((t) => `UPDATE library.${t} SET agent_id='${now}' WHERE agent_id='${old}';`).join(' ')} UPDATE library.processing_tasks SET client_id='${now}' WHERE client_id='${old}'; COMMIT`);
if (process.env.JOURNALS) {
  // What the owner's app still has of every collection that ran and did not finish: one file for each.
  const [{ manifest }] = await rows("SELECT capabilities->'model_manifests'->>0 AS manifest FROM clients WHERE kind='desktop' AND capabilities ? 'model_manifests' ORDER BY last_seen_at DESC LIMIT 1");
  const left = await rows(`SELECT DISTINCT ON (c.id) c.id AS campaign, c.profile_username AS username, j.id AS job, r.id AS run, r.resolved_config->>'config_version' AS v,
     to_char(r.lease_expires_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS until
     FROM campaigns c JOIN jobs j ON j.campaign_id=c.id JOIN job_runs r ON r.job_id=j.id WHERE c.state='open' AND c.agent_id='${now}'
     ORDER BY c.id, (j.state IN ('succeeded','failed','cancelled')), r.started_at DESC`);
  const folder = join(around, 'data', 'data', 'client', 'saved-runs');
  mkdirSync(folder, { recursive: true, mode: 0o700 });
  for (const { campaign, username, job, run: id, v, until: lease } of left)
    writeFileSync(join(folder, `${campaign}.json`), JSON.stringify({ campaign: { campaign_id: campaign, exhausted: false, job: { job_id: job, lease_expires_at: lease, resolution_intent: null, run_id: id }, processing_model_manifest: v === '3' ? '9ca302fb3a47e0fcb771758fb0cfa24c188278686a1bdccb39463a7e91d26e85' : manifest, profile_username: username }, records: [], version: 3 }), { mode: 0o600 });
  say({ shard: SHARD, journals: left.length, old: left.filter(({ v }) => v === '3').length });
}
const began = new Date().toISOString();
await app.start();
await rested();
const first = await app.run(['collect', profiles[0].username, '--wait', '--timeout', '60']);
await until('the sign-in', 90, async () => (await app.status()).signedIn === true);
await app.run(['stop']);
say({ shard: SHARD, ready: new Date().toISOString(), first: first.answers.at(-1)?.error?.code, profiles: profiles.length });

const everybody = await rows('SELECT username, id FROM profiles ORDER BY length(username) DESC');
const hide = (text) => everybody.reduce((all, { username, id }) => all.replaceAll(username, `#${id}`), text);
// The end of a stop. An app that stays paused is counted, and freed the only way that works: go on once, stop again.
const openRequests = () => { try { return JSON.parse(readFileSync(join(around, 'data', 'data', 'client', 'protocol-outbox.json'), 'utf8')).records.map(({ operation }) => operation); } catch { return []; } };
const ended = async (row) => {
  const over = (run) => ['idle', 'done'].includes(run.state);
  await app.reached(over, 'the end of the work', 45).catch(async (error) => {
    row.stop = hide(error.message).slice(0, 200);
    row.open = openRequests();
    await app.run(['resume']);
    await sleep(8000);
    await app.run(['stop'], { seconds: 120 });
    await app.reached(over, 'the end of the work', 90).then(() => { row.freed = true; }, () => { row.freed = false; });
  });
};
const facts = async (id) => (await rows(`SELECT (SELECT count(*) FROM receipts r JOIN jobs j ON j.id=r.job_id WHERE r.kind='asset' AND j.profile_id=${id} AND r.state='retained') AS saved,
  (SELECT count(*) FROM processing_tasks u WHERE u.kind='upload' AND u.profile_id=${id} AND u.state='retained') AS stored,
  (SELECT count(*) FROM job_posts p JOIN jobs j ON j.id=p.job_id WHERE j.profile_id=${id} AND p.job_state IN ('accepted')) AS accepted,
  (SELECT json_agg(json_build_object('job',left(j.id::text,8),'state',j.state,'v',s.document->>'config_version','runs',(SELECT count(*) FROM job_runs r WHERE r.job_id=j.id),'open',(SELECT count(*) FROM receipts r WHERE r.job_id=j.id AND r.kind='asset' AND r.state NOT IN ('retained','filtered')))) FROM jobs j JOIN settings s ON s.id=j.config_revision_id WHERE j.profile_id=${id} AND j.state NOT IN ('succeeded','failed','cancelled')) AS jobs`))[0];
async function goes(username, id, before, enough) {
  const began = Date.now(), trail = [];
  let listed = false;
  const asked = await app.run(['collect', username]);
  if (asked.code !== 0) trail.push(`collect:${asked.answers.at(-1)?.error?.code ?? asked.code}`);
  for (;;) {
    await sleep(1000);
    const { run } = await app.status();
    const seen = [run.state, run.situation, run.step].filter(Boolean).join(' ');
    if (trail.at(-1) !== seen) trail.push(seen);
    if (run.postsTotal !== undefined) listed = true;
    const seconds = Math.round((Date.now() - began) / 1000);
    const end = (how) => ({ how, listed, posts: `${run.postsDone}/${run.postsTotal ?? '?'}`, found: run.found, situation: run.situation, seconds, trail: trail.slice(-25) });
    if (asked.code === 0 && run.state === 'working' && run.profile !== undefined && run.profile !== username) return { ...end('OTHER PROFILE'), other: everybody.find((one) => one.username === run.profile)?.id };
    if (run.state === 'done') return end('done');
    if (run.state === 'needs_you') return end('STOPPED');
    if (run.state === 'idle' && seconds > 20) return end('IDLE');
    if (listed && enough) {
      if (await enough()) return end('back');
    } else if (listed) {
      // A photo that the NAS lost and that is taken again has its receipt already, so its upload is counted.
      const now = await facts(id);
      if (now.saved > before.saved || now.stored > before.stored) return end('saved');
    }
    if (seconds > Number(MINUTES) * (enough ? 180 : 60)) return end('SLOW'); // the next job reads the list and takes the new posts first
  }
}
for (const { id, no, username, known } of profiles) {
  const row = { no, id, known, from: new Date().toISOString() };
  try {
    await rested();
    row.before = await facts(id);
    row.first = await goes(username, id, row.before);
    if (/[A-Z]/.test(row.first.how)) {
      row.log = (await app.logs(300)).filter(({ level }) => /warn|error/i.test(level ?? '')).slice(-6).map((line) => hide(JSON.stringify(line)).slice(0, 600));
      row.again = await goes(username, id, row.before);
    }
    const stop = await app.run(['stop'], { seconds: 120 });
    await ended(row);
    if (stop.code !== 0) row.stopCode = stop.answers.at(-1)?.error?.code;
    row.after = await facts(id);
  } catch (error) {
    row.error = hide(String(error.message)).slice(0, 600);
    await app.run(['stop'], { seconds: 120 }).catch(() => {});
  }
  row.to = new Date().toISOString();
  say(row);
}
// The owner deletes photos of finished posts on the NAS, and the same collection goes on.
const taken = new Set();
const deep = Number(process.env.EXTRA ?? 0);
if (deep) {
  const chosen = await rows(`SELECT j.profile_id AS id, count(*) AS posts FROM jobs j JOIN job_posts p ON p.job_id=j.id AND p.job_state='accepted' JOIN post_photos s ON s.post_id=p.post_id JOIN photo_locations l ON l.id=s.location_id AND l.state='retained'
    WHERE j.state='queued' AND j.profile_id IN (${profiles.map(({ id }) => id).join(',')}) GROUP BY 1 HAVING count(DISTINCT p.post_id)>1 ORDER BY 2 DESC LIMIT 3`);
  for (const { id } of chosen) {
    const { username } = profiles.find((one) => one.id === id);
    const row = { lost: id, from: new Date().toISOString() };
    try {
      await rested();
      const gone = await rows(`SELECT DISTINCT ON (p.post_id) p.post_id AS post, l.relative_path AS path FROM jobs j JOIN job_posts p ON p.job_id=j.id AND p.job_state='accepted' JOIN post_photos s ON s.post_id=p.post_id JOIN photo_locations l ON l.id=s.location_id AND l.state='retained'
        WHERE j.state='queued' AND j.profile_id=${id} ORDER BY p.post_id DESC LIMIT 3`);
      for (const { path } of gone) { rmSync(join('/archive', path)); taken.add(path); }
      row.deleted = gone.length;
      // The server looks at the folder again when its last look is ten minutes old. The test does not wait for that.
      await sql(`UPDATE library.processing_tasks SET created_at=created_at-interval '11 minutes',finished_at=finished_at-interval '11 minutes' WHERE kind='archive_scan' AND state='done' AND job_id IS NOT NULL AND profile_id=${id}`);
      row.before = await facts(id);
      row.first = await goes(username, id, { saved: row.before.saved + gone.length - 1, stored: row.before.stored + gone.length - 1 });
      if (/[A-Z]/.test(row.first.how)) {
        row.log = (await app.logs(300)).filter(({ level }) => /warn|error/i.test(level ?? '')).slice(-4).map((line) => hide(JSON.stringify(line)).slice(0, 500));
        row.again = await goes(username, id, { saved: row.before.saved + gone.length - 1, stored: row.before.stored + gone.length - 1 });
      }
      await app.run(['stop'], { seconds: 120 });
      await ended(row);
      const kept = await rows(`SELECT s.post_id AS post, l.relative_path AS path FROM post_photos s JOIN photo_locations l ON l.id=s.location_id AND l.state='retained' WHERE s.post_id IN (${gone.map(({ post }) => post).join(',')})`);
      const there = ({ path }) => existsSync(join('/archive', path));
      row.back = gone.filter(({ post }) => kept.some((one) => one.post === post && there(one))).length;
      row.unseen = kept.filter((one) => !there(one)).length;
      row.after = await facts(id);
    } catch (error) { row.error = hide(String(error.message)).slice(0, 500); await app.run(['stop'], { seconds: 120 }).catch(() => {}); }
    say(row);
  }
  // Another profile is chosen again and again, at any moment of the work.
  const outbox = () => { try { return JSON.parse(readFileSync(join(around, 'data', 'data', 'client', 'protocol-outbox.json'), 'utf8')).records.map(({ operation }) => operation); } catch { return []; } };
  const many = { freeAfter: [], switches: 0, refused: [], stuck: [], stopped: [] };
  for (let i = 0; i < deep; i++) {
    const { id, username } = profiles[Math.floor(chance() * profiles.length)];
    if (i % 10 === 0) await rested();
    const asked = await app.run(['collect', username]);
    if (asked.code !== 0) many.refused.push({ i, id, code: asked.answers.at(-1)?.error?.code ?? asked.code });
    const roll = chance();
    const wait = roll < 0.3 ? chance() * 500 : roll < 0.4 ? chance() * 3000 : 7000 + chance() * 16_000;
    await sleep(wait);
    const { run } = await app.status();
    if (run.state === 'needs_you') many.stopped.push({ i, id, situation: run.situation, last: hide(JSON.stringify((await app.logs(60)).filter(({ level }) => /warn|error/i.test(level ?? '')).slice(-2))).slice(0, 700) });
    await app.run(['stop'], { seconds: 120 });
    const asks = Date.now();
    let left = 25;
    while (left-- > 0 && !['idle', 'done'].includes((await app.status()).run.state)) await sleep(1000);
    many.switches += 1;
    many.freeAfter.push(Date.now() - asks);
    if (left < 0) {
      const now = (await app.status()).run;
      many.stuck.push({ i, id, wait: Math.round(wait), step: run.step, state: now.state, situation: now.situation, open: outbox() });
      await app.run(['resume']);
      await sleep(8000);
      await app.run(['stop'], { seconds: 120 });
      await app.reached((one) => ['idle', 'done'].includes(one.state), 'the end of the work', 60).catch(() => { many.stuck.at(-1).still = true; });
    }
  }
  const times = many.freeAfter.sort((a, b) => a - b);
  many.freeAfter = { middle: times[times.length >> 1], longest: times.at(-1) };
  say({ shard: SHARD, ...many });
  // A job leaves a lost photo of a post that it had whole to the next one. So the job is ended, and the next
  // one has to bring it: within the limit, and after the new posts. The profile with the least left shows it soonest,
  // and one with many older losses may need the whole limit for those.
  const [short] = await rows(`SELECT j.profile_id AS id, j.id AS job, (SELECT count(*) FROM job_posts p WHERE p.job_id=j.id AND p.job_state IN ('discovered','actionable')) AS left FROM jobs j
    WHERE j.state='queued' AND j.profile_id IN (${profiles.map(({ id }) => id).join(',')})
      AND (SELECT count(DISTINCT p.post_id) FROM job_posts p JOIN post_photos s ON s.post_id=p.post_id JOIN photo_locations l ON l.id=s.location_id AND l.state='retained' WHERE p.job_id=j.id AND p.job_state='accepted')>1
      AND (SELECT count(DISTINCT s.post_id) FROM post_photos s JOIN posts o ON o.id=s.post_id JOIN photo_locations l ON l.id=s.location_id AND l.state='missing' WHERE o.profile_id=j.profile_id)<=15
    ORDER BY 3, 1 LIMIT 1`);
  if (short && short.left <= Number(process.env.LEFT ?? 80)) {
    const { id, job, left } = short;
    const { username } = profiles.find((one) => one.id === id);
    const row = { next: id, left, from: new Date().toISOString() };
    try {
      await rested();
      const gone = await rows(`SELECT DISTINCT ON (p.post_id) p.post_id AS post, s.id AS slide, l.relative_path AS path FROM job_posts p JOIN post_photos s ON s.post_id=p.post_id JOIN photo_locations l ON l.id=s.location_id AND l.state='retained'
        WHERE p.job_id='${job}' AND p.job_state='accepted' ORDER BY p.post_id DESC LIMIT 3`);
      for (const { path } of gone) { rmSync(join('/archive', path)); taken.add(path); }
      row.deleted = gone.length;
      // The app is at another profile when it is ended, as when the owner ends it on the server's screen.
      const another = profiles.find((one) => one.id !== id);
      if (another) {
        await app.run(['collect', another.username]);
        await sleep(8000);
        await app.run(['stop'], { seconds: 120 });
        await ended(row);
      }
      await until('the end of the job', 60, () => server.ask('jobs', 'cancel', job, '--yes').then(() => true, () => false));
      const here = async () => (await rows(`SELECT l.relative_path AS path FROM post_photos s JOIN photo_locations l ON l.id=s.location_id AND l.state='retained' WHERE s.id IN (${gone.map(({ slide }) => slide).join(',')})`)).filter(({ path }) => existsSync(join('/archive', path))).length;
      row.first = await goes(username, id, undefined, async () => await here() === gone.length);
      await app.run(['stop'], { seconds: 120 });
      await ended(row);
      row.back = await here();
      const [after] = await rows(`WITH mine AS (SELECT p.*, p.discovery_disposition='missing_photo' AS again FROM job_posts p WHERE p.job_id=(SELECT id FROM jobs WHERE profile_id=${id} ORDER BY created_at DESC LIMIT 1)), met AS (SELECT min(updated_at) AS at FROM mine WHERE again AND job_state='accepted')
        SELECT (SELECT job_id<>'${job}' FROM mine LIMIT 1) AS other, (SELECT count(*) FROM mine WHERE again) AS again, (SELECT count(*) FROM mine, met WHERE NOT again AND (job_state IN ('discovered','actionable') OR job_state='accepted' AND updated_at > at + interval '30 seconds')) AS late`);
      Object.assign(row, after);
    } catch (error) { row.error = hide(String(error.message)).slice(0, 500); await app.run(['stop'], { seconds: 120 }).catch(() => {}); }
    row.to = new Date().toISOString();
    say(row);
  }
}
// Nothing may be missing or kept twice after all of it: the records against each other and against the files.
{
  const count = async (query) => Number(await sql(query));
  const since = `timestamptz '${began}'`;
  const places = await rows(`SELECT id, file_id AS file, relative_path AS path, observed_byte_size AS size, created_at AS made, verified_at AS verified,
    (SELECT string_agg(s.post_id||':'||s.slide_index||':'||s.status, ' ') FROM post_photos s WHERE s.location_id=photo_locations.id) AS slides FROM photo_locations WHERE state='retained' AND created_at::timestamptz >= ${since}`);
  const whole = { shard: SHARD, check: true, newPlaces: places.length };
  const without = ({ path, size }) => { try { const there = statSync(join('/archive', path)).size; return there === Number(size) ? undefined : there; } catch (error) { return error.code; } };
  // Deleted by this test and not looked for since is no fault. What is left is looked at twice.
  whole.deletedAndNotSeen = places.filter((place) => without(place) !== undefined && taken.has(place.path)).length;
  const odd = places.filter((place) => without(place) !== undefined && !taken.has(place.path)).map(({ path, ...place }) => ({ ...place, at: new Date().toISOString(), there: without({ path, size: place.size }), path }));
  if (odd.length) await sleep(20_000);
  whole.noFile = odd.filter((place) => without(place) !== undefined).length;
  whole.odd = odd.map(({ path, ...place }) => ({ ...place, later: without({ path, size: place.size }) ?? 'fits' }));
  // A post that this job opened for a deleted photo must not be closed without it.
  whole.closedWithoutPhoto = taken.size ? await count(`SELECT count(*) FROM library.post_photos s JOIN library.photo_locations l ON l.id=s.location_id AND l.state='missing' AND l.verified_at::timestamptz >= ${since}
    JOIN library.job_posts p ON p.post_id=s.post_id AND p.job_state='accepted' AND p.discovery_disposition='missing_photo' AND p.updated_at > l.verified_at::timestamptz JOIN library.jobs j ON j.id=p.job_id AND j.state='queued' WHERE s.status='saved'`) : 0;
  // Nor may a photo be lost, but the ones deleted above wait for the next job.
  whole.savedWithoutPlace = await count(`SELECT count(*) FROM library.post_photos s LEFT JOIN library.photo_locations l ON l.id=s.location_id WHERE s.status='saved' AND s.updated_at::timestamptz >= ${since} AND l.state IS DISTINCT FROM 'retained'
    AND NOT (l.state IS NOT DISTINCT FROM 'missing' AND l.relative_path IN ('',${[...taken].map((path) => `'${path.replaceAll("'", "''")}'`).join(',') || "''"}))
    AND NOT EXISTS (SELECT 1 FROM library.job_posts p WHERE p.post_id=s.post_id AND p.job_state IN ('actionable','discovered'))`); // one that waits for its turn is not lost
  whole.sameFileTwice = await count(`SELECT count(*) FROM (SELECT file_id FROM library.photo_locations WHERE state='retained' GROUP BY 1 HAVING count(*)>1 AND bool_or(created_at::timestamptz >= ${since})) x`);
  whole.samePathTwice = await count(`SELECT count(*) FROM (SELECT relative_path FROM library.photo_locations WHERE state='retained' GROUP BY 1 HAVING count(*)>1) x`);
  whole.slideTwice = await count(`SELECT count(*) FROM (SELECT post_id, slide_index FROM library.post_photos GROUP BY 1,2 HAVING count(*)>1) x`);
  whole.donePosts = await count(`SELECT count(*) FROM library.job_posts p WHERE p.job_state='accepted' AND p.updated_at::timestamptz >= ${since}`);
  whole.doneButOpenSlide = await count(`SELECT count(DISTINCT p.post_id) FROM library.job_posts p JOIN library.post_photos s ON s.post_id=p.post_id WHERE p.job_state='accepted' AND p.updated_at::timestamptz >= ${since} AND s.status NOT IN ('saved','filtered','skipped_video','duplicate','skipped')`);
  whole.doneWithoutSlide = await count(`SELECT count(*) FROM library.job_posts p WHERE p.job_state='accepted' AND p.updated_at::timestamptz >= ${since} AND NOT EXISTS (SELECT 1 FROM library.post_photos s WHERE s.post_id=p.post_id)`);
  whole.states = await rows(`SELECT s.status, count(*) FROM post_photos s WHERE s.updated_at::timestamptz >= ${since} GROUP BY 1`);
  const known = new Set((await rows(`SELECT relative_path AS path FROM photo_locations`)).map(({ path }) => path));
  const found = [];
  const walk = (folder) => { for (const one of readdirSync(join('/archive', folder), { withFileTypes: true })) { const path = folder ? `${folder}/${one.name}` : one.name; if (one.isDirectory()) walk(path); else if (!known.has(path) && statSync(join('/archive', path)).ctimeMs >= Date.parse(began)) found.push(path); } };
  walk('');
  whole.filesNotKnown = found.length;
  whole.kinds = [...new Set(found.map((path) => path.split('/').at(-1).replace(/[0-9a-f-]{8,}|[\p{L}\d_]+(?=\.\w+$)/gu, '*').slice(0, 40)))].slice(0, 5);
  say(whole);
}
say({ shard: SHARD, end: new Date().toISOString() });
await app.quit().catch(() => {});
await site.stop();
process.exit(0);
