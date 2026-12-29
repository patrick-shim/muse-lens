// The addresses of Instagram that the app knows. No other file spells them out.
export const DOMAIN = 'instagram.com';
/** Every page is opened here. A link may leave out the `www`. */
export const HOST = `www.${DOMAIN}`;
export const HOSTS = [HOST, DOMAIN];
export const ORIGIN = `https://${HOST}`;
export const HOME = `${ORIGIN}/`;
export const SIGN_IN = `${HOME}accounts/login/`;
/** What a page of Instagram loads. */
export const LOADED = [`*://*.${DOMAIN}/*`, `wss://*.${DOMAIN}/*`, '*://*.cdninstagram.com/*', '*://*.fbcdn.net/*'];

export const profileAddress = (name: string) => `${HOME}${name}/`;
const POSTS = `${HOME}p/`;
export const postAddress = (code: string) => `${POSTS}${code}/`;
export const isPost = (address: string) => address.startsWith(POSTS);
/** Exactly the one form in which the engine names a post. */
export const isPostAddress = (address: string) => isPost(address) && /^[A-Za-z0-9_-]{1,64}\/$/.test(address.slice(POSTS.length));
/** Instagram asks for something on these pages, also when the owner changes the account. */
export const signingIn = (address: string) => ['accounts/', 'challenge/'].some((page) => address.startsWith(HOME + page));
/** Lists, posts or the front page. As `shows_content` in clients/engine/src/browser/address.rs. */
export function showsContent(address: string): boolean {
  if (!address.startsWith(HOME)) return false;
  const [first = '', second, third, ...more] = address
    .slice(HOME.length)
    .replace(/[?#].*$/, '')
    .replace(/\/$/, '')
    .split('/');
  const posts = ['p', 'reel', 'reels', 'tv'];
  if (second === undefined) return true;
  if (third === undefined)
    return posts.includes(first) || ['reels', 'tagged', 'saved'].includes(second);
  return more.length === 0 && posts.includes(second);
}

/** Where Instagram may send its owner to answer something. The app itself never opens these. */
const OWNERS = [DOMAIN, 'facebook.com', 'meta.com'];
export function forOwner(address: string): boolean {
  try {
    const { protocol, hostname } = new URL(address);
    return protocol === 'https:' && OWNERS.some((domain) => `.${hostname}`.endsWith(`.${domain}`));
  } catch {
    return false;
  }
}

/** The name of a site, to tell the owner where they are asked for something. Nothing else of the address is kept. */
export function siteOf(address: string): string | undefined {
  try {
    const { protocol, hostname } = new URL(address);
    return protocol === 'https:' && /^[a-z0-9.-]{1,100}$/.test(hostname) ? hostname : undefined;
  } catch {
    return undefined;
  }
}

/** The address, when it is one of Instagram's own pages. */
export function onInstagram(address: string): URL | null {
  try {
    const url = new URL(address);
    return url.protocol === 'https:' && `.${url.hostname}`.endsWith(`.${DOMAIN}`) ? url : null;
  } catch {
    return null;
  }
}
/** A page or its data. Photos, statistics and other sites are not. */
export function loadsPosts(address: string, page: boolean, data: boolean): boolean {
  const url = onInstagram(address);
  return url !== null && (page || (data && /^\/(?:api|graphql)\//.test(url.pathname)));
}
