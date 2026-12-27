// An Instagram on this computer, for the browser of the app and for the engine that fetches the
// photos. A test publishes posts on it, breaks it and mends it.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:https';
import { join } from 'node:path';
import { draw } from './drawing.mjs';
import { system } from './system.mjs';

const page = readFileSync(new URL('instagram.html', import.meta.url), 'utf8');
const DAY = 86_400_000;

function certificate(folder) {
  const at = (name) => join(folder, name);
  const openssl = (...words) => execFileSync(system.openssl, words, { stdio: 'ignore' });
  writeFileSync(at('leaf.ext'), 'subjectAltName=DNS:*.instagram.com,DNS:instagram.com,DNS:*.cdninstagram.com\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n');
  openssl('req', '-x509', '-nodes', '-newkey', 'rsa:2048', '-days', '7', '-subj', '/CN=Soak', '-keyout', at('ca.key'), '-out', at('ca.crt'));
  openssl('req', '-nodes', '-newkey', 'rsa:2048', '-subj', '/CN=instagram.com', '-keyout', at('leaf.key'), '-out', at('leaf.csr'));
  openssl('x509', '-req', '-in', at('leaf.csr'), '-CA', at('ca.crt'), '-CAkey', at('ca.key'), '-CAcreateserial', '-days', '7', '-extfile', at('leaf.ext'), '-out', at('leaf.crt'));
  return { key: readFileSync(at('leaf.key')), cert: readFileSync(at('leaf.crt')) };
}

export class Instagram {
  /** By name: the posts of an account, newest first. */
  accounts = new Map();
  /** What was asked, in order: { at, host, path }. */
  asked = [];
  /** Every connection is dropped, as without a network. */
  offline = false;
  /** Every page is answered with 429. */
  tooMany = false;
  /** Milliseconds before every answer. */
  slow = 0;
  /** Photos that are not there, by id. */
  gone = new Set();
  #photos = new Map();
  #server;

  static async start({ folder, port }) {
    const site = new Instagram();
    site.authority = join(folder, 'ca.crt');
    site.#server = createServer(certificate(folder), (request, answer) => void site.#answer(request, answer));
    await new Promise((done, failed) => site.#server.once('error', failed).listen(port, '127.0.0.1', done));
    return site;
  }
  async stop() {
    this.#server.closeAllConnections();
    await new Promise((done) => this.#server.close(done));
  }

  /** A new post with one photo for each of `kinds`: 'person', 'none' or 'unsure'. */
  publish(account, kinds, time = Date.now()) {
    const posts = this.accounts.get(account) ?? [];
    this.accounts.set(account, posts);
    const number = posts.length + 1;
    const code = `S${createHash('sha256').update(`${account}/${number}`).digest('base64url').replace(/[-_]/g, 'x').slice(0, 10)}`;
    const post = { code, time: new Date(time).toISOString(), caption: `글 ${number}`, photos: kinds.map((kind, slide) => ({ id: `${code}_${slide + 1}`, kind })) };
    for (const { id, kind } of post.photos) this.#photos.set(id, kind);
    posts.unshift(post);
    return post;
  }
  /** New posts of an account, given oldest first. Those of a new account are days apart. */
  open(account, posts) {
    const apart = this.accounts.has(account) ? 1000 : 2 * DAY;
    posts.forEach((kinds, i) => this.publish(account, kinds, Date.now() - (posts.length - i) * apart));
  }
  photo(id) {
    return draw(id, this.#photos.get(id));
  }

  async #answer(request, answer) {
    const host = request.headers.host ?? '';
    const path = request.url ?? '/';
    this.asked.push({ at: Date.now(), host, path });
    if (this.slow) await new Promise((done) => setTimeout(done, this.slow));
    if (this.offline) return void request.socket.destroy();
    const send = (status, headers = {}, body = '') => answer.writeHead(status, headers).end(body);
    if (host.includes('cdninstagram')) {
      const id = /\/([^/?]+)\.png/.exec(path)?.[1];
      if (!this.#photos.has(id) || this.gone.has(id)) return send(404);
      const bytes = this.photo(id);
      return send(200, { 'content-type': 'image/png', 'content-length': bytes.length, 'access-control-allow-origin': '*' }, bytes);
    }
    if (this.tooMany) return send(429);
    const place = path.split('?')[0];
    if (place !== '/accounts/login/' && !/^\/([\w.]+\/)?(p\/\w+\/?)?$/.test(place)) return send(404);
    // This Instagram knows everybody who comes, so opening any page signs in.
    const lasting = 'Path=/; Secure; Max-Age=8640000; Domain=.instagram.com';
    const cookies = /sessionid=/.test(request.headers.cookie ?? '') ? {} : { 'set-cookie': [`sessionid=soak; HttpOnly; ${lasting}`, `ds_user_id=1234567; ${lasting}`] };
    const data = Object.fromEntries([...this.accounts].map(([name, posts]) => [name, { name, posts }]));
    send(200, { 'content-type': 'text/html; charset=utf-8', ...cookies }, page.replace('/*DATA*/{}', () => JSON.stringify(data)));
  }
}
