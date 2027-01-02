// A stand-in for the server: the built screens, and `/web/v1` over invented data, with the
// same content security policy. No real account or photo appears here.
import { createECDH, createHash } from 'node:crypto';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { Cleanup } from './cleanup.mjs';
import { ComputerDesk } from './computers.mjs';
import { Gallery } from './gallery.mjs';
import { NasCheck } from './nas.mjs';
import { Records, isRecords } from './records.mjs';
import { SettingsDesk, isSettings } from './settings.mjs';

const dist = fileURLToPath(new URL('../dist/', import.meta.url));
const CSP =
  "default-src 'none'; font-src 'self'; style-src 'self'; script-src 'self'; img-src 'self'; connect-src 'self'; worker-src 'self'; manifest-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";
const TYPES = { js: 'text/javascript', css: 'text/css', svg: 'image/svg+xml', png: 'image/png', woff2: 'font/woff2' };
const NAMES = ['haru', 'minseo', 'jiwoo', 'yuna', 'sora', 'eunji', 'nari', 'dahye'];
const ENGLISH = { server: 'It is on', database: 'Its certificate has to be replaced soon', archive: 'Photos can be saved', backup: 'The last backup worked', captions: '12 photos wait for a caption' };
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const later = (minutes) => new Date(Date.now() + minutes * 60_000).toISOString();

function invented(count) {
  const profiles = Array.from({ length: count }, (_, i) => ({
    id: i + 1,
    username: `demo_${NAMES[i % NAMES.length]}_${String(i + 1).padStart(4, '0')}`,
    folder: `데모 ${NAMES[i % NAMES.length]} ${i + 1}`,
    state: i % 17 === 5 ? 'paused' : 'on',
    priority: 'normal',
    version: 1,
    last_check: i % 9 === 4 ? null : ago(60 * (i % 90) + 5),
    photos: i % 9 === 4 ? 0 : (i * 137) % 21000,
    work: null,
  }));
  const computers = ['거실 Mac', '작업 PC', '서재 노트북'];
  const running = computers.map((computer, i) => ({
    job_id: `job-${i}`,
    profile_id: i + 1,
    username: profiles[i].username,
    computer,
    started_at: ago(12 + i),
    post: i === 2 ? null : 40 + i * 30,
    posts: i === 2 ? null : 212,
    photos_saved: 349 + i,
    photos_there: 64,
    photos_left: 12,
    photos_without_person: 71,
    photos_failed: i,
  }));
  for (const job of running) profiles[job.profile_id - 1].work = { computer: job.computer };
  const waiting = [
    { reason: 'rate_limited', until: later(400), computer: '작업 PC' },
    { reason: 'signed_out', computer: '서재 노트북' },
    ...Array.from({ length: 48 }, () => ({ reason: 'waiting_for_computer' })),
  ].map((job, i) => ({ job_id: `wait-${i}`, profile_id: i + 4, username: profiles[i + 3].username, ...job }));
  for (const job of waiting)
    profiles[job.profile_id - 1].work = { waiting: job.reason, until: job.until, computer: job.computer };
  /** The posts without all of their photos, by the id of the profile. */
  const skipped = {
    1: Array.from({ length: 60 }, (_, i) => ({
      post: `demo_post_${i + 1}`, url: `https://www.instagram.com/p/demo_post_${i + 1}/`, published_at: i % 7 === 6 ? null : ago(1500 * (i + 1)),
      reason: ['download_failed', 'publication_unavailable', i === 5 ? 'no_person' : null][i % 3], missing_photos: i % 3 === 2 ? 3 : 0, tries: 1 + (i % 4), last_try: ago(90),
      next: ['next_run', 'on_request', 'later', 'outside_dates'][i % 4],
    })),
  };
  return {
    profiles,
    skipped,
    progress: {
      running,
      waiting,
      waiting_total: 997,
      problems: [
        { kind: 'database_certificate', count: 9, at: ago(-9 * 1440) },
        { kind: 'failed_photos', username: profiles[7].username, count: 3, at: ago(300) },
      ],
      health: [
        { part: 'server', tone: 'ok', text: '켜져 있습니다' },
        { part: 'database', tone: 'warn', text: '인증서를 곧 바꿔야 합니다' },
        { part: 'archive', tone: 'ok', text: '사진을 저장할 수 있습니다', at: ago(2) },
        { part: 'backup', tone: 'ok', text: '백업이 끝났습니다', at: ago(420) },
        { part: 'captions', tone: 'ok', text: '사진 12장이 캡션을 기다립니다', at: ago(1) },
      ],
      today: { photos_saved: 1349, photos_without_person: 71, photos_failed: 3, profiles_finished: 12 },
      computers: computers.map((name) => ({ name, online: true, version: '0.00.12', last_seen: ago(0) })),
    },
  };
}

export async function serve({ profiles = 1000, port = 0 } = {}) {
  const gallery = new Gallery();
  const made = invented(profiles);
  const state = {
    ...made,
    records: new Records(made.profiles.map((one) => one.username)),
    /** The language that the server is set to. */
    language: 'ko',
    gallery,
    cleanup: new Cleanup(gallery),
    nas: new NasCheck(),
    computers: new ComputerDesk(),
    settings: new SettingsDesk(),
    /** Whether this is the address at home. */
    home: true,
    signedIn: true,
    /** Every `/web/v1` request is cut off, as when the network is gone. */
    down: false,
    csrf: 'fixture-token',
    changes: [],
    reads: 0,
    update: { version: '0.00.12', build: 161, database: 3, automatic: true, checked_at: ago(2), state: 'up_to_date' },
    phones: { key: createECDH('prime256v1').generateKeys('base64url'), phones: [] },
    maintenance: { state: 'working', left: { computers: 3, photos: 36, captions: 1 } },
  };
  const streams = new Set();
  const answered = new Map();

  const json = (response, status, body) => {
    response.writeHead(status, { 'content-type': 'application/json', 'content-security-policy': CSP });
    response.end(JSON.stringify(body));
  };
  const refuse = (response, status, code, extra = {}) =>
    json(response, status, { code, message: code, retryable: status >= 500, ...extra });

  async function handle(request, response) {
    const url = new URL(request.url, 'http://fixture');
    const path = url.pathname;
    if (path.startsWith('/app/assets/')) {
      const content = await readFile(dist + path.slice(5)).catch(() => undefined);
      if (!content) return response.writeHead(404).end();
      response.writeHead(200, { 'content-type': TYPES[path.split('.').pop()] });
      return response.end(content);
    }
    if (path === '/app/phone.js' || path === '/app/phone.webmanifest') {
      const type = path.endsWith('.js') ? TYPES.js : 'application/manifest+json';
      response.writeHead(200, { 'content-type': type, 'content-security-policy': CSP });
      return response.end(await readFile(dist + path.slice(5)));
    }
    if (path === '/logout') {
      if (state.down) return request.socket.destroy();
      let form = '';
      for await (const chunk of request) form += chunk;
      if (state.signedIn && new URLSearchParams(form).get('csrf_token') !== state.csrf) return response.writeHead(403).end();
      state.signedIn = false;
      return response.writeHead(303, { location: '/login' }).end();
    }
    if (path === '/login') {
      response.writeHead(200, { 'content-type': 'text/html' });
      return response.end('<!doctype html><title>login</title><h1>Sign in</h1>');
    }
    if (/^\/app(\/(progress|gallery|cleanup|profiles|collections|computers|server|settings))?$/.test(path)) {
      response.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'content-security-policy': CSP });
      return response.end((await readFile(dist + 'index.html', 'utf8')).replace('lang="en"', `lang="${state.language}"`));
    }
    if (!path.startsWith('/web/v1/')) return response.writeHead(404).end();
    if (state.down) return request.socket.destroy();
    if (!state.signedIn) return refuse(response, 401, 'unauthorized');

    if (path === '/web/v1/session') return json(response, 200, { username: 'admin', csrf_token: state.csrf, gallery: state.home });
    if (path === '/web/v1/events') {
      response.writeHead(200, { 'content-type': 'text/event-stream', 'content-security-policy': CSP });
      response.write(': open\n\n');
      streams.add(response);
      return response.on('close', () => streams.delete(response));
    }
    if (path === '/web/v1/progress') {
      state.reads += 1;
      // The words about its parts come from the server itself.
      const health = state.progress.health?.map((one) => ({ ...one, text: (state.language === 'en' && ENGLISH[one.part]) || one.text }));
      return json(response, 200, { ...state.progress, health });
    }
    if (request.method === 'GET' && path === '/web/v1/update') return json(response, 200, state.update);
    if (request.method === 'GET' && path === '/web/v1/phones') return json(response, 200, state.phones);
    if (request.method === 'GET' && path === '/web/v1/maintenance') return json(response, 200, state.maintenance);
    const [, holder] = path.match(/^\/web\/v1\/profiles\/(\d+)\/skipped$/) ?? [];
    if (holder) {
      const posts = state.skipped[holder] ?? [];
      const from = Number(url.searchParams.get('cursor') ?? 0);
      const next_cursor = from + 50 < posts.length ? String(from + 50) : null;
      return json(response, 200, { total: posts.length, posts: posts.slice(from, from + 50), next_cursor });
    }
    if (request.method === 'GET' && path === '/web/v1/profiles') {
      const q = (url.searchParams.get('q') ?? '').toLowerCase();
      const wanted = url.searchParams.get('state');
      const found = state.profiles.filter(
        (p) =>
          (wanted ? p.state === wanted : p.state !== 'archived') &&
          (p.username.includes(q) || p.folder.toLowerCase().includes(q)),
      );
      const place = { highest: 0, high: 1, normal: 2 };
      found.sort((a, b) => place[a.priority] - place[b.priority]);
      const from = Number(url.searchParams.get('cursor') ?? 0);
      return json(response, 200, {
        profiles: found.slice(from, from + 100),
        total: found.length,
        next_cursor: from + 100 < found.length ? String(from + 100) : null,
      });
    }

    const tidies = state.home && /^\/web\/v1\/(duplicates|trash)/.test(path);
    if (request.method === 'GET' && tidies) return json(response, 200, state.cleanup.read(path, url.searchParams));
    const sets = state.home && isSettings(path);
    if (request.method === 'GET' && sets) return json(response, 200, state.settings.facts(path));
    const recorded = state.home && isRecords(path);
    if (request.method === 'GET' && recorded) return json(response, 200, state.records.facts(path, url.searchParams));
    const checks = state.home && path.startsWith('/web/v1/archive-check');
    const connects = state.home && path.startsWith('/web/v1/computers');
    if (request.method === 'GET' && (checks || connects)) return json(response, 200, (checks ? state.nas : state.computers).facts);
    if (request.method === 'GET' && state.home && path.startsWith('/web/v1/photos')) {
      const { status = 200, type, body } = state.gallery.read(path, url.searchParams);
      if (!type) return json(response, status, body);
      response.writeHead(status, { 'content-type': type, 'content-security-policy': CSP });
      return response.end(body);
    }

    let text = '';
    for await (const chunk of request) text += chunk;
    const body = JSON.parse(text);
    if (request.headers['x-csrf-token'] !== state.csrf) return refuse(response, 403, 'invalid_csrf');
    assertUuid(body.request_id);
    state.changes.push({ method: request.method, path, ...body });
    if (answered.has(body.request_id)) return json(response, 200, answered.get(body.request_id));
    if (state.home && (path.startsWith('/web/v1/photos/') || path.startsWith('/web/v1/captions/'))) {
      const { status, body: answer } = state.gallery.change(`${request.method} ${path}`, body);
      if (status === 200) answered.set(body.request_id, answer);
      return json(response, status, answer);
    }
    if (tidies || checks || connects || sets || recorded) {
      const of = recorded ? state.records : sets ? state.settings : checks ? state.nas : connects ? state.computers : state.cleanup;
      const { status, body: answer } = of.change(path, body);
      if (status === 200) answered.set(body.request_id, answer);
      if (status === 200 && path.endsWith('/photo-choice')) state.records.choosesPhotos(body.change.choice);
      return json(response, status, answer);
    }
    const done = (status, profile) => {
      answered.set(body.request_id, profile);
      json(response, status, profile);
      push({ kind: 'profile', id: String(profile.id) });
    };
    if (path === '/web/v1/phones') {
      const id = createHash('sha256').update(body.endpoint).digest('hex').replace(/^(.{8})(.{4})(.{4})(.{4})(.{12}).*$/, '$1-$2-$3-$4-$5');
      state.phones.phones = [...state.phones.phones.filter((phone) => phone.id !== id), { id, name: body.name, added_at: ago(0), failed: false }];
      return json(response, 200, state.phones);
    }
    if (path.startsWith('/web/v1/phones/')) {
      const [, id, step] = path.match(/^\/web\/v1\/phones\/([0-9a-f-]+)\/(\w+)$/);
      const phone = state.phones.phones.find((one) => one.id === id);
      if (step === 'remove') state.phones.phones = state.phones.phones.filter((one) => one !== phone);
      else phone.reached_at = ago(0);
      return json(response, 200, state.phones);
    }
    if (path === '/web/v1/maintenance') {
      state.maintenance = body.stop
        ? { state: 'stopping', since: ago(0), left: { computers: 1, photos: 2, captions: 0 } }
        : { ...state.maintenance, state: 'starting', left: { computers: 0, photos: 0, captions: 0 } };
      return json(response, 200, state.maintenance);
    }
    if (path === '/web/v1/update/agree') {
      if (body.build !== state.update.next?.build) return refuse(response, 409, 'conflict');
      return json(response, 200, state.update);
    }
    if (path.startsWith('/web/v1/profiles/delete')) {
      const chosen = body.profiles.map((one) => state.profiles.find((profile) => profile.id === one.id));
      if (path.endsWith('/plan')) return json(response, 200, { can_delete: true, profiles: chosen.map((one) => ({ id: one.id, row_version: one.version, unfinished_jobs: 0, username: one.username })) });
      state.profiles = state.profiles.filter((one) => !chosen.includes(one));
      return json(response, 200, { deleted: chosen.length });
    }
    if (path === '/web/v1/profiles') {
      const username = body.username.replace(/^@/, '').toLowerCase();
      if (!/^[a-z0-9._]{1,30}$/.test(username)) return refuse(response, 422, 'invalid_request');
      if (state.profiles.some((p) => p.username === username)) return refuse(response, 409, 'profile_exists');
      if (state.profiles.some((p) => p.folder === body.folder)) return refuse(response, 409, 'folder_taken');
      const profile = { id: state.profiles.length + 1, username, folder: body.folder, state: 'on', priority: 'normal', version: 1, last_check: null, photos: 0, work: null };
      state.profiles.unshift(profile);
      return done(201, profile);
    }
    const [, asked] = path.match(/^\/web\/v1\/profiles\/(\d+)\/skipped\/retry$/) ?? [];
    if (asked) {
      for (const post of state.skipped[asked])
        if (['later', 'on_request'].includes(post.next) && (!body.posts.length || body.posts.includes(post.post))) post.next = 'next_run';
      return done(200, {});
    }
    const [, id, step] = path.match(/^\/web\/v1\/profiles\/(\d+)(?:\/(\w+))?$/);
    const profile = state.profiles.find((p) => p.id === Number(id));
    if (body.version !== profile.version) return refuse(response, 409, 'profile_changed', { profile });
    if (step === 'archive' && profile.work && !profile.work.waiting) return refuse(response, 409, 'profile_busy');
    if (step === 'pause') profile.state = 'paused';
    else if (step === 'resume') profile.state = 'on';
    else if (step === 'archive') profile.state = 'archived';
    else if (step === 'restore') profile.state = 'on';
    else if (step === 'priority') profile.priority = body.priority;
    else Object.assign(profile, { username: body.username, folder: body.folder });
    profile.version += 1;
    return done(200, profile);
  }

  function assertUuid(value) {
    if (!/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(value))
      throw new Error(`Not a request ID: ${value}`);
  }
  function push(event) {
    for (const stream of streams) stream.write(`data: ${JSON.stringify(event)}\n\n`);
  }

  const server = createServer((request, response) =>
    handle(request, response).catch((error) => {
      console.error(error);
      response.writeHead(500).end();
    }),
  );
  await new Promise((resolve) => server.listen(port, '127.0.0.1', resolve));
  return {
    url: `http://127.0.0.1:${server.address().port}`,
    state,
    push,
    streams,
    cut() {
      for (const stream of streams) stream.destroy();
    },
    close() {
      server.closeAllConnections();
      return new Promise((resolve) => server.close(resolve));
    },
  };
}
