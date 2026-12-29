// Which addresses count as a page of Instagram, and which two are the same page.
import { HOME, HOSTS, postAddress, profileAddress } from '../instagram/instagram';
import { ClientFault, username } from '../base/protocol';

export function instagramURL(value: string): boolean {
  try {
    const u = new URL(value);
    return (
      u.protocol === 'https:' &&
      HOSTS.includes(u.hostname) &&
      !u.username &&
      !u.password &&
      !u.port
    );
  } catch {
    return false;
  }
}
export function addressURL(value: string): string {
  const v = value.trim().replace(/^@/, '');
  const url = v.includes('://') ? v : profileAddress(v.toLowerCase());
  if (!instagramURL(url) || (!v.includes('://') && !username(v.toLowerCase())))
    throw new ClientFault('configuration');
  return url;
}
export function publicAddress(value: string): string {
  try {
    const u = new URL(value);
    return instagramURL(value) ? u.origin + u.pathname : HOME;
  } catch {
    return HOME;
  }
}
/** Match the engine's canonical_url without accepting URL-normalized raw paths. */
export function canonicalRoute(raw: string, observed: boolean): string | null {
  try {
    if (Buffer.byteLength(raw) > 4096 || /[\p{Cc}\p{White_Space}]/u.test(raw) || raw.includes('\\'))
      return null;
    const url = new URL(raw);
    if (!instagramURL(raw) || (!observed && (raw.includes('?') || raw.includes('#')))) return null;
    const schemeEnd = raw.indexOf('://');
    if (schemeEnd < 0) return null;
    const authority = schemeEnd + 3;
    const boundary = raw.slice(authority).search(/[/?#]/);
    const authorityEnd = boundary < 0 ? raw.length : authority + boundary;
    const suffix = raw.slice(authorityEnd).search(/[?#]/);
    const path = raw.slice(authorityEnd, suffix < 0 ? raw.length : authorityEnd + suffix);
    if (path !== url.pathname || !path.startsWith('/') || path.includes('//')) return null;
    const parts = path.slice(1).replace(/\/$/, '').split('/');
    const first = parts[0];
    if (
      parts.length === 1 &&
      first !== undefined &&
      username(first.replace(/^@/, '').toLowerCase())
    )
      return profileAddress(first.toLowerCase());
    const code = parts[1];
    if (
      parts.length === 2 &&
      first !== undefined &&
      ['p', 'reel', 'tv'].includes(first) &&
      code !== undefined &&
      /^[A-Za-z0-9_-]{1,64}$/.test(code)
    )
      return postAddress(code);
    return null;
  } catch {
    return null;
  }
}
export function sameRoute(observed: string, requested: string): boolean {
  const expected = canonicalRoute(requested, false);
  return expected !== null && canonicalRoute(observed, true) === expected;
}
