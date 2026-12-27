// A stand-in for the server: the built screens, and `/web/v1` over invented data, with the
// same content security policy. No real account or photo appears here.
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';

const dist = fileURLToPath(new URL('../dist/', import.meta.url));
const CSP =
  "default-src 'none'; font-src 'self'; style-src 'self'; script-src 'self'; img-src 'self'; connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";
const TYPES = { js: 'text/javascript', css: 'text/css', svg: 'image/svg+xml', woff2: 'font/woff2' };
const NAMES = ['haru', 'minseo', 'jiwoo', 'yuna', 'sora', 'eunji', 'nari', 'dahye'];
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
  return {
    profiles,
    progress: {
      running,
      waiting,
      waiting_total: 997,
      problems: [
        { kind: 'database_certificate', count: 9, at: ago(-9 * 1440) },
        { kind: 'failed_photos', username: profiles[7].username, count: 3, at: ago(300) },
      ],
      today: { photos_saved: 1349, photos_without_person: 71, photos_failed: 3, profiles_finished: 12 },
      computers: computers.map((name) => ({ name, online: true, last_seen: ago(0) })),
    },
  };
}

export async function serve({ profiles = 1000, port = 0 } = {}) {
  const state = {
    ...invented(profiles),
    signedIn: true,
    /** Every `/web/v1` request is cut off, as when the network is gone. */
    down: false,
    csrf: 'fixture-token',
    changes: [],
    reads: 0,
    update: { version: '0.00.12', build: 161, automatic: true, checked_at: ago(2), state: 'up_to_date' },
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
    if (path === '/login') {
      response.writeHead(200, { 'content-type': 'text/html' });
      return response.end('<!doctype html><title>login</title><h1>Sign in</h1>');
    }
    if (['/app', '/app/profiles', '/app/progress'].includes(path)) {
      response.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'content-security-policy': CSP });
      return response.end(await readFile(dist + 'index.html'));
    }
    if (!path.startsWith('/web/v1/')) return response.writeHead(404).end();
    if (state.down) return request.socket.destroy();
    if (!state.signedIn) return refuse(response, 401, 'unauthorized');

    if (path === '/web/v1/session') return json(response, 200, { username: 'admin', csrf_token: state.csrf });
    if (path === '/web/v1/events') {
      response.writeHead(200, { 'content-type': 'text/event-stream', 'content-security-policy': CSP });
      response.write(': open\n\n');
      streams.add(response);
      return response.on('close', () => streams.delete(response));
    }
    if (path === '/web/v1/progress') {
      state.reads += 1;
      return json(response, 200, state.progress);
    }
    if (request.method === 'GET' && path === '/web/v1/update') return json(response, 200, state.update);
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

    let text = '';
    for await (const chunk of request) text += chunk;
    const body = JSON.parse(text);
    if (request.headers['x-csrf-token'] !== state.csrf) return refuse(response, 403, 'invalid_csrf');
    assertUuid(body.request_id);
    state.changes.push({ method: request.method, path, ...body });
    if (answered.has(body.request_id)) return json(response, 200, answered.get(body.request_id));
    const done = (status, profile) => {
      answered.set(body.request_id, profile);
      json(response, status, profile);
      push({ kind: 'profile', id: String(profile.id) });
    };
    if (path === '/web/v1/update/agree') {
      if (body.build !== state.update.next?.build) return refuse(response, 409, 'conflict');
      return json(response, 200, state.update);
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
