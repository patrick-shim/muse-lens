// An Instagram on this computer, for the browser of the app and for the engine that fetches the
// photos. A test publishes posts on it, breaks it and mends it.
import { execFileSync } from 'node:child_process';
import { X509Certificate, createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:https';
import { join } from 'node:path';
import { draw, tall } from './drawing.mjs';
import { system } from './system.mjs';

/** What Instagram may ask of the owner instead of showing a page: where, and in which words. */
const QUESTIONS = {
  code: { at: '/challenge/action/AXG1/', words: '보안 코드를 입력하세요', label: '보안 코드', field: true },
  codeentry: { at: '/auth_platform/codeentry/', words: '이메일을 확인하세요', label: '코드', field: true },
  human: { at: '/auth_platform/recaptcha/', words: '사람인지 확인해 주세요' },
  suspicious: { at: undefined, words: '의심스러운 로그인 시도가 있었습니다. 본인이 맞나요?' },
  automated: { at: undefined, words: '계정에서 자동화된 활동이 의심됩니다' },
  facebook: { on: 'www.facebook.com', at: '/checkpoint/', words: '본인인지 확인해 주세요' },
  unknown: { on: 'verify.example.com', at: '/step/', words: '본인인지 확인해 주세요' },
  strange: { at: '/some/new/step/', words: '새로운 약관을 읽어 주세요' },
  // Its address could be that of a profile, and nothing on it says what it is.
  bare: { at: '/another_step/', html: '<!doctype html><meta charset=utf-8><title>x</title><h1>One more step</h1><form action="/answered/"><button style="font-size:20px;padding:14px 40px">OK</button></form>' },
};
const question = ({ words, label, field, html }) => html ?? `<!doctype html><meta charset="utf-8"><title>Instagram</title><body style="margin:0;font:20px sans-serif">
<main style="display:grid;place-content:center;gap:20px;min-height:100vh"><h2>${words}</h2><form action="/answered/">
${field ? `<label>${label} <input name="code" autocomplete="off" autofocus pattern="123456" required style="font-size:20px"></label>` : ''}
<button style="font-size:20px;padding:14px 40px">확인</button></form></main>`;
const page = readFileSync(new URL('instagram.html', import.meta.url), 'utf8');
const DAY = 86_400_000;
/**
 * So wide are the photos that owners send. As the real one does it, a page
 * offers 640, 1080 and the original, but of one from 3000 on only the first two. The first post
 * after the start of the app has the original of those as well.
 */
const ORIGINALS = [3024, 1440, 1080, 3024];
const LARGE = 3000;
/** The page that shows the photos asks for this one. */
const SHOWN = 1080;
const SMALL = 640;

function certificate(folder) {
  const at = (name) => join(folder, name);
  const openssl = (...words) => execFileSync(system.openssl, words, { stdio: 'ignore' });
  writeFileSync(at('leaf.ext'), 'subjectAltName=DNS:*.instagram.com,DNS:instagram.com,DNS:*.cdninstagram.com,DNS:*.facebook.com,DNS:verify.example.com\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n');
  openssl('req', '-x509', '-nodes', '-newkey', 'rsa:2048', '-days', '7', '-subj', '/CN=Soak', '-keyout', at('ca.key'), '-out', at('ca.crt'));
  openssl('req', '-nodes', '-newkey', 'rsa:2048', '-subj', '/CN=instagram.com', '-keyout', at('leaf.key'), '-out', at('leaf.csr'));
  openssl('x509', '-req', '-in', at('leaf.csr'), '-CA', at('ca.crt'), '-CAkey', at('ca.key'), '-CAcreateserial', '-days', '7', '-extfile', at('leaf.ext'), '-out', at('leaf.crt'));
  return { key: readFileSync(at('leaf.key')), cert: readFileSync(at('leaf.crt')) };
}

const LETTERS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';
/** The code of a post as the platform gives it: it tells when the post was made. */
function codeOf(time, number) {
  const id = (BigInt(Math.floor(time) - 1_314_220_021_721) << 23n) | BigInt(number);
  return Array.from({ length: 11 }, (_, at) => LETTERS[Number((id >> BigInt(6 * (10 - at))) & 63n)]).join('');
}

export class Instagram {
  /** The codes of new posts tell when they were made, as real ones do. */
  datedCodes = false;
  /** By name: the posts of an account, newest first. */
  accounts = new Map();
  /** What was asked, in order: { at, host, path }. */
  asked = [];
  /** Every connection is dropped, as without a network. */
  offline = false;
  /** Every page is answered with 429, or only the rest of every list with 'lists'. */
  tooMany = false;
  /** So many posts a list has before it asks for more. */
  shows = 12;
  /** The number of the account that every page signs in. */
  login = 1234567;
  /** Whoever is signed in with one of these stays so, when `login` is another one. */
  stay = new Set();
  /** Milliseconds before every answer. */
  slow = 0;
  /** Photos that are not there, by id. */
  gone = new Set();
  /** Photos, by id, that the page asks for and never gets, as when the network changes just then. */
  cut = new Set();
  /** Photos that Instagram sends as another file now, by id. */
  redone = new Set();
  /** Posts, by code, whose page has old photo addresses the next time that it is opened. */
  old = new Set();
  /** Posts, by code, whose address opens the profile instead. */
  elsewhere = new Set();
  /** Posts whose address leads to another profile, by code: { to, after }, drawn after so many milliseconds. */
  leads = new Map();
  /**
   * Accounts whose posts are not shown, by name: 'private' says so, 'gone' has no page any more,
   * and 'blank' never loads its list and does not say why.
   */
  hidden = new Map();
  /** Posts, by code, that their owner put on top of the profile, however old they are. */
  pinned = new Set();
  /** Its pages of posts are made in another way than the app knows. */
  redesigned = false;
  /** What it asks of the owner before it shows anything again, by a name of `QUESTIONS`. */
  asks = undefined;
  /** How often the owner has answered it. */
  answered = 0;
  #photos = new Map();
  #sums = new Map();
  #retired = new Set();
  #drawn = new Map();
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

  /** A new post with one photo for each of `kinds`: 'person', 'none' or 'unsure', and with a 'video'. */
  publish(account, kinds, time = Date.now()) {
    const posts = this.accounts.get(account) ?? [];
    this.accounts.set(account, posts);
    const number = (this.#published += 1);
    const code = this.datedCodes ? codeOf(time, number) : `S${createHash('sha256').update(`${account}/${number}`).digest('base64url').replace(/[-_]/g, 'x').slice(0, 10)}`;
    const post = { code, time: new Date(time).toISOString(), caption: `글 ${number}`, photos: kinds.map((kind, slide) => ({ id: `${code}_${slide + 1}`, kind })) };
    for (const { id, kind } of post.photos) this.#photos.set(id, kind);
    posts.unshift(post);
    return post;
  }
  /** The same photos in a new post of another account. */
  again(post, account) {
    // The list goes from one time to the next: it stands first, so nothing below may be newer or have the same time.
    const newest = Date.parse(this.accounts.get(account)?.[0]?.time ?? 0);
    this.publish(account, [], Math.max(Date.now(), newest + 1000)).photos.push(...post.photos);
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
  /** So wide is what the owner of a photo sent. */
  #original(id) { return ORIGINALS[createHash('sha256').update(id).digest()[0] % ORIGINALS.length]; }
  /** Every width in which a page may offer it, the largest first. */
  #widths(id, all) {
    const original = this.#original(id);
    return [...new Set([original, SHOWN, SMALL])].filter((width) => width <= original && (all || width < LARGE));
  }
  photo(id, width = this.#original(id)) {
    const key = `${id} ${width} ${this.redone.has(id)}`;
    const drawn = this.#drawn.get(key) ?? draw(this.redone.has(id) ? `${id} again` : id, this.#photos.get(id), width);
    this.#drawn.set(key, drawn);
    if (this.#drawn.size > 300) this.#drawn.delete(this.#drawn.keys().next().value);
    return drawn;
  }
  /** The files that a photo may be kept as: always the largest that its page offered. */
  largest(id) {
    return [...new Set([true, false].map((all) => this.#widths(id, all)[0]))].map((width) => this.photo(id, width));
  }
  /** The SHA-256 of each of these. Drawing thousands of photos again for every look would take longer than the test. */
  sums(id) {
    const key = `${id} ${this.redone.has(id)}`;
    if (!this.#sums.has(key)) this.#sums.set(key, this.largest(id).map((bytes) => createHash('sha256').update(bytes).digest('hex')));
    return this.#sums.get(key);
  }
  /** Nobody opens this account any more, and no page carries its posts along. The books still know them. */
  retire(account) { this.#retired.add(account); }
  /** Everything works again. What its posts are stays as it is. */
  mend() {
    Object.assign(this, { offline: false, tooMany: false, shows: 12, login: 1234567, slow: 0, redesigned: false, asks: undefined });
    for (const some of [this.stay, this.gone, this.cut, this.old, this.elsewhere, this.leads, this.hidden]) some.clear();
  }
  /** What a page has of one photo: all its addresses, and the one that it shows. */
  #offered({ id, kind }, until, all) {
    const candidates = this.#widths(id, all).map((width) => ({ width, height: tall(width), url: `https://scontent.cdninstagram.com/v/${id}.png?stp=dst-jpg_e35${width === this.#original(id) ? '' : `_p${width}x${width}`}_tt6&oe=${until}` }));
    const at = (wanted) => candidates.find(({ width }) => width === wanted).url;
    return { id, kind, src: at(SHOWN), small: at(SMALL), original_width: this.#original(id), original_height: tall(this.#original(id)), image_versions2: { candidates } };
  }

  /** The posts as the page at `place` has them: every photo address is good for some days. */
  #dated(posts, place, all = false) {
    const second = (days) => Math.floor((Date.now() + days * DAY) / 1000).toString(16).toUpperCase();
    return posts.map((post) => {
      const old = place.includes(`/p/${post.code}`) && this.old.delete(post.code);
      return { ...post, pinned: this.pinned.has(post.code), photos: post.photos.map((photo) => this.#offered(photo, second(old ? -1 : 4), all)) };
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
      const id = /\/([^/?]+)\.png/.exec(path)?.[1];
      if (this.cut.has(id) && 'sec-fetch-dest' in request.headers) return void request.socket.destroy();
      if (!this.#photos.has(id) || this.gone.has(id)) return send(404);
      // A browser that has a photo already shows it, however old its address is.
      const until = /[?&]oe=(\w+)/.exec(path)?.[1];
      if (until && parseInt(until, 16) * 1000 < Date.now() && !('sec-fetch-dest' in request.headers)) return send(403, {}, 'URL signature expired');
      const width = Number(/_p(\d+)x/.exec(path)?.[1] ?? this.#original(id));
      const bytes = this.photo(id, width);
      return send(200, { 'content-type': 'image/png', 'content-length': bytes.length, 'access-control-allow-origin': '*' }, bytes);
    }
    if (this.tooMany === true || (this.tooMany && path.startsWith('/graphql/'))) return send(429);
    // An open list goes on after its last post with what is there by now.
    const place = path.split('?')[0];
    if (place === '/graphql/query') return send(200, { 'content-type': 'application/json' }, JSON.stringify(this.#dated(this.accounts.get(new URLSearchParams(path.split('?')[1]).get('username')) ?? [], place)));
    if (this.asks) {
      const { on = 'www.instagram.com', at, field } = QUESTIONS[this.asks];
      if (place === '/answered/' && (!field || path.endsWith('?code=123456'))) {
        this.asks = undefined;
        this.answered++;
        return send(302, { location: 'https://www.instagram.com/' });
      }
      if (at && (place !== at || !host.startsWith(on))) return send(302, { location: `https://${on}${at}` });
      return send(200, { 'content-type': 'text/html; charset=utf-8' }, question(QUESTIONS[this.asks]));
    }
    if (place !== '/accounts/login/' && !/^\/([\w.]+\/)?(p\/[\w-]+\/?)?$/.test(place)) return send(404);
    const [moved] = [...this.elsewhere].filter((code) => place.includes(`/p/${code}`));
    if (moved) return send(302, { location: `/${[...this.accounts].find(([, posts]) => posts.some((post) => post.code === moved))[0]}/` });
    const led = [...this.leads].find(([code]) => place.includes(`/p/${code}`))?.[1];
    if (led) return send(302, { location: `/${led.to}/` });
    const after = [...this.leads.values()].find(({ to }) => place === `/${to}/`)?.after ?? 0;
    // This Instagram knows everybody who comes, so opening any page signs in.
    const lasting = 'Path=/; Secure; Max-Age=8640000; Domain=.instagram.com';
    const has = request.headers.cookie ?? '';
    // This one is gone when the app ends. Without it a post is the first one of a start.
    const first = place.includes('/p/') && !has.includes('rur=');
    const cookies = { 'set-cookie': [
      ...([this.login, ...this.stay].some((login) => has.includes(`ds_user_id=${login}`)) ? [] : [`sessionid=soak; HttpOnly; ${lasting}`, `ds_user_id=${this.login}; ${lasting}`]),
      ...(first ? ['rur=soak; Path=/; Secure; HttpOnly; Domain=.instagram.com'] : []),
    ] };
    const data = Object.fromEntries([...this.accounts].filter(([name]) => this.hidden.get(name) !== 'gone' && !this.#retired.has(name)).map(([name, posts]) => [name, { name, posts: this.#dated(posts, place, first), hidden: this.hidden.get(name) }]));
    let shown = this.redesigned ? page.replaceAll('article', 'section').replaceAll('<time ', '<span ') : page;
    if (after) shown = shown.replace(/<nav>.*?<\/nav>/, '').replace("route(true)});route();", `route(true)});setTimeout(route,${after});`);
    // As the real one: the page comes with the photos of its own post, for whoever reads them there.
    const code = /\/p\/([\w-]+)/.exec(place)?.[1];
    const own = Object.values(data).flatMap(({ posts }) => posts).find((post) => post.code === code);
    const media = own && { require: [['ScheduledServerJS', 'handle', null, [{ data: { xdt_api__v1__media__shortcode__web_info: { items: [{ code, carousel_media: own.photos }] } } }]]] };
    send(200, { 'content-type': 'text/html; charset=utf-8', ...cookies }, shown.replace('/*DATA*/{}', () => JSON.stringify(data)).replace('/*SHOWS*/12', String(this.shows))
      .replace('<nav>', () => `${media ? `<script type="application/json">${JSON.stringify(media)}</script>` : ''}<nav>`));
  }
}
