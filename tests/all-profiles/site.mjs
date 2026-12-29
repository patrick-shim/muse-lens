// An Instagram on this computer, for the browser of the app and for the engine that fetches the
// photos. A test publishes posts on it, breaks it and mends it.
import { execFileSync } from 'node:child_process';
import { X509Certificate, createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:https';
import { join } from 'node:path';
import { draw } from '../soak/world/drawing.mjs';
import { system } from '../soak/world/system.mjs';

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
  /** The number of the account that every page signs in. */
  login = 1234567;
  /** Milliseconds before every answer. */
  slow = 0;
  /** Photos that are not there, by id. */
  gone = new Set();
  /** Photos that Instagram sends as another file now, by id. */
  redone = new Set();
  /** Posts, by code, whose page has old photo addresses the next time that it is opened. */
  old = new Set();
  /** Posts, by code, whose address opens the profile instead. */
  elsewhere = new Set();
  /**
   * Accounts whose posts are not shown, by name: 'private' says so, 'gone' has no page any more,
   * and 'blank' never loads its list and does not say why.
   */
  hidden = new Map();
  /** Its pages of posts are made in another way than the app knows. */
  redesigned = false;
  #photos = new Map();
  #paths = new Map();
  #published = 0;
  #server;

  static async start({ folder, port }) {
    const site = new Instagram();
    site.authority = join(folder, 'ca.crt');
    const shown = certificate(folder);
    // The browser takes this one certificate as a good one. With all errors ignored it would call the
    // page insecure, and the app would not believe that a post is gone.
    const key = new X509Certificate(shown.cert).publicKey.export({ type: 'spki', format: 'der' });
    site.trusted = `--ignore-certificate-errors-spki-list=${createHash('sha256').update(key).digest('base64')}`;
    site.#server = createServer(shown, (request, answer) => void site.#answer(request, answer));
    await new Promise((done, failed) => site.#server.once('error', failed).listen(port, '127.0.0.1', done));
    return site;
  }
  async stop() {
    this.#server.closeAllConnections();
    await new Promise((done) => this.#server.close(done));
  }

  /** Posts as the database has them, newest first: { code, time, photos: [{ id, kind, host, path }] }. */
  seed(account, posts) {
    for (const { photos } of posts) for (const { id, kind, path } of photos) { this.#photos.set(id, kind); if (path) this.#paths.set(path, id); }
    this.accounts.set(account, posts);
  }

  /** A new post with one photo for each of `kinds`: 'person', 'none' or 'unsure', and with a 'video'. */
  publish(account, kinds, time = Date.now()) {
    const posts = this.accounts.get(account) ?? [];
    this.accounts.set(account, posts);
    const number = (this.#published += 1);
    const code = `S${createHash('sha256').update(`${account}/${number}`).digest('base64url').replace(/[-_]/g, 'x').slice(0, 10)}`;
    const post = { code, time: new Date(time).toISOString(), caption: `글 ${number}`, photos: kinds.map((kind, slide) => ({ id: `${code}_${slide + 1}`, kind })) };
    for (const { id, kind } of post.photos) this.#photos.set(id, kind);
    posts.unshift(post);
    return post;
  }
  /** The same photos in a new post of another account. */
  again(post, account) {
    // The list goes from one time to the next, so no two posts have the same one.
    this.publish(account, [], Date.now() - 60_000 + this.#published * 1000).photos.push(...post.photos);
  }
  /** The owner of a post takes the photo at `place` out of it. */
  takeOut(post, place) { post.photos.splice(place, 1); }
  /** The same, and a new one comes at its end. */
  change(post, place, kind) {
    this.takeOut(post, place);
    const id = `${post.code}_new${this.#photos.size}`;
    this.#photos.set(id, kind);
    post.photos.push({ id, kind });
  }
  /** New posts of an account, given oldest first. Those of a new account are days apart. */
  open(account, posts) {
    const apart = this.accounts.has(account) ? 1000 : 2 * DAY;
    posts.forEach((kinds, i) => this.publish(account, kinds, Date.now() - (posts.length - i) * apart));
  }
  /** Its owner deletes a post. */
  remove(account, code) {
    this.accounts.set(account, this.accounts.get(account).filter((post) => post.code !== code));
  }
  photo(id) {
    return draw(this.redone.has(id) ? `${id} again` : id, this.#photos.get(id), 480);
  }

  /** The posts as the page at `place` has them: every photo address is good for some days. */
  #dated(posts, place) {
    const second = (days) => Math.floor((Date.now() + days * DAY) / 1000).toString(16).toUpperCase();
    return posts.map((post) => {
      const old = place.includes(`/p/${post.code}`) && this.old.delete(post.code);
      return { ...post, photos: post.photos.map((photo) => ({ ...photo, until: second(old ? -1 : 4) })) };
    });
  }

  async #answer(request, answer) {
    const host = request.headers.host ?? '';
    const path = request.url ?? '/';
    this.asked.push({ at: Date.now(), host, path, byPage: 'sec-fetch-dest' in request.headers });
    if (this.slow) await new Promise((done) => setTimeout(done, this.slow));
    if (this.offline) return void request.socket.destroy();
    const send = (status, headers = {}, body = '') => answer.writeHead(status, headers).end(body);
    if (host.includes('cdninstagram')) {
      if (path.endsWith('.mp4')) return send(200, { 'content-type': 'video/mp4' });
      const id = this.#paths.get(path.split('?')[0]) ?? /\/v\/([^/?]+)\.png/.exec(path)?.[1];
      if (!this.#photos.has(id) || this.gone.has(id)) return send(404);
      // A browser that has a photo already shows it, however old its address is.
      const until = /[?&]oe=(\w+)/.exec(path)?.[1];
      if (until && parseInt(until, 16) * 1000 < Date.now() && !('sec-fetch-dest' in request.headers)) return send(403, {}, 'URL signature expired');
      const bytes = this.photo(id);
      return send(200, { 'content-type': 'image/png', 'content-length': bytes.length, 'access-control-allow-origin': '*' }, bytes);
    }
    if (this.tooMany) return send(429);
    // An open list goes on after its last post with what is there by now.
    if (path.startsWith('/live/')) return send(200, { 'content-type': 'application/json' }, JSON.stringify(this.accounts.get(path.slice(6)) ?? []));
    const place = path.split('?')[0];
    if (place !== '/accounts/login/' && !/^\/([\w.]+\/)?(p\/[\w-]+\/?)?$/.test(place)) return send(404);
    const [moved] = [...this.elsewhere].filter((code) => place.includes(`/p/${code}`));
    if (moved) return send(302, { location: `/${[...this.accounts].find(([, posts]) => posts.some((post) => post.code === moved))[0]}/` });
    // This Instagram knows everybody who comes, so opening any page signs in.
    const lasting = 'Path=/; Secure; Max-Age=8640000; Domain=.instagram.com';
    const cookies = (request.headers.cookie ?? '').includes(`ds_user_id=${this.login}`) ? {} : { 'set-cookie': [`sessionid=soak; HttpOnly; ${lasting}`, `ds_user_id=${this.login}; ${lasting}`] };
    const data = Object.fromEntries([...this.accounts].filter(([name, posts]) => place.split('/')[1] === name || posts.some(({ code }) => place.includes(`/p/${code}`))).map(([name, posts]) => [name, { name, posts: this.#dated(posts, place), hidden: this.hidden.get(name) }]));
    send(200, { 'content-type': 'text/html; charset=utf-8', ...cookies }, (this.redesigned ? page.replaceAll('article', 'section').replaceAll('<time ', '<span ') : page).replace('/*DATA*/{}', () => JSON.stringify(data)));
  }
}
