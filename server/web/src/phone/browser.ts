// What this browser can do about notifications, and how it is asked for them.
import { say } from '../words/say';
export type Ability =
  | 'ready'
  /** The address is not encrypted: no browser allows notifications there. */
  | 'needs_https'
  /** An iPhone allows them only to a page on its home screen. */
  | 'needs_home_screen'
  /** The window of the desktop app, which notifies by itself. */
  | 'in_app'
  /** The owner said no before. Only the settings of the browser can change it. */
  | 'denied'
  | 'cannot';

const PROGRAM = '/app/phone.js';

const apple = () => /iPhone|iPad/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);

export function ability(): Ability {
  if (navigator.userAgent.includes(' Electron/')) return 'in_app';
  if (!isSecureContext) return 'needs_https';
  if ('serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window)
    return Notification.permission === 'denied' ? 'denied' : 'ready';
  return apple() ? 'needs_home_screen' : 'cannot';
}

/** The name under which this browser is listed. */
export function ownName(): string {
  const { userAgent } = navigator;
  if (/iPad/.test(userAgent) || (/Macintosh/.test(userAgent) && navigator.maxTouchPoints > 1)) return say('iPad');
  if (/iPhone/.test(userAgent)) return say('iPhone');
  if (/Android/.test(userAgent)) return say('Android phone');
  if (/Macintosh/.test(userAgent)) return say('Browser on a Mac');
  if (/Windows/.test(userAgent)) return say('Browser on Windows');
  return say('Browser');
}

const bytes = (text: string) =>
  Uint8Array.from(atob(text.replaceAll('-', '+').replaceAll('_', '/')), (one) => one.charCodeAt(0));
const same = (one: ArrayBuffer | null, other: Uint8Array) =>
  one !== null && one.byteLength === other.length && new Uint8Array(one).every((value, at) => value === other[at]);

/** The id under which the server keeps a browser: it is made of the address, as there. */
async function idOf(endpoint: string): Promise<string> {
  const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(endpoint)));
  const hex = [...hash.slice(0, 16)].map((value) => value.toString(16).padStart(2, '0')).join('');
  return hex.replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, '$1-$2-$3-$4-$5');
}

/** Which of the listed phones this browser is. */
export async function ownId(): Promise<string | undefined> {
  if (ability() !== 'ready') return undefined;
  const registration = await navigator.serviceWorker.getRegistration('/app/');
  const subscription = await registration?.pushManager.getSubscription();
  return subscription ? idOf(subscription.endpoint) : undefined;
}

export interface Subscribed {
  endpoint: string;
  p256dh: string;
  auth: string;
}

/** Asks the owner, then the service of the browser's maker. Call it from a press of a button. */
export async function subscribe(key: string): Promise<Subscribed | 'denied'> {
  // First of all, as a browser takes the press for an answer only for a moment.
  if ((await Notification.requestPermission()) !== 'granted') return 'denied';
  await navigator.serviceWorker.register(PROGRAM, { scope: '/app/' });
  const { pushManager } = await navigator.serviceWorker.ready;
  const wanted = bytes(key);
  let subscription = await pushManager.getSubscription();
  // One that was made for another key of the server gets nothing any more.
  if (subscription && !same(subscription.options.applicationServerKey, wanted)) {
    await subscription.unsubscribe();
    subscription = null;
  }
  subscription ??= await pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: wanted });
  const { endpoint, keys } = subscription.toJSON();
  if (!endpoint || !keys?.p256dh || !keys.auth) throw new Error('The browser gave no complete subscription.');
  return { endpoint, p256dh: keys.p256dh, auth: keys.auth };
}

/** This browser gives its address back. The server forgets it by itself, if this fails. */
export async function unsubscribe(): Promise<void> {
  const registration = await navigator.serviceWorker.getRegistration('/app/');
  await (await registration?.pushManager.getSubscription())?.unsubscribe();
}
