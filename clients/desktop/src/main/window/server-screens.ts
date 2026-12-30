// The screens of the server in a window of their own. The key of its connection is the one that
// the engine had the server vouch for just before, and no other. The pages are those of a
// website to this app: they get nothing of it, and lead nowhere else.
import { BrowserWindow, screen, session, shell, type Certificate, type Session, type WebContents } from 'electron';
import { createHash, X509Certificate } from 'node:crypto';
import { PRODUCT_NAME } from '../../shared/release';
import type { ProfileAnswer, ServerScreen } from '../../shared/view';
import { background } from './main-window';
import { Presence, type PresenceNeeds, type WindowState } from './presence';
import { spoken } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

/** While the server does not answer, it is asked so often. */
const AGAIN = 5_000;
/** Whoever left an open window alone for longer has gone. */
const LEFT_ALONE = 30 * 60_000;
/** A page that was left for another one, or became a file to save. */
const ABORTED = -3;
const NOTE = 'data:text/html;charset=utf-8,';
const note = (text: string) =>
  `${NOTE}${encodeURIComponent(
    `<!doctype html><html lang="${spoken()}"><meta name="color-scheme" content="light dark"><title>.</title><body style="display:grid;place-items:center;height:100vh;margin:0;font:16px system-ui"><p role="status">${text}</p>`,
  )}`;
const waiting = () => note(say('The server is not reached. It is being connected again.'));
/** An update of the server failed, and the version before it is back. */
const wentBack = () => note(say('The server went back to an earlier version and cannot be used in this window. Open it again from the app, and it opens in the browser.'));
const isNote = (url: string) => url.startsWith(NOTE);

type Place = { address: string; key: string | null };
export type ServerScreensNeeds = Omit<PresenceNeeds, 'signingIn'> & {
  /** Where the screens are, as the engine finds out: see `profile_admin.rs`. */
  ask(): Promise<ProfileAnswer>;
  /** The server is away, or here again. */
  noted(code: 'server_screen_away' | 'server_screen_back'): void;
};

function placeIn({ status, body }: ProfileAnswer): Place | undefined {
  const { address, key } = (body ?? {}) as Partial<Place>;
  if (status !== 200 || typeof address !== 'string' || !/^https?:\/\//.test(address)) return undefined;
  return { address: new URL(address).origin, key: typeof key === 'string' ? key : null };
}

/** The SHA-256 of the public key, as the server vouches for it. The rest of its certificate says nothing. */
export function keyOf({ data }: Pick<Certificate, 'data'>): string | undefined {
  try {
    const key = new X509Certificate(data).publicKey.export({ type: 'spki', format: 'der' });
    return createHash('sha256').update(key).digest('hex');
  } catch {
    return undefined;
  }
}

export class ServerScreens {
  readonly #needs: ServerScreensNeeds;
  #window: BrowserWindow | undefined;
  #presence: Presence | undefined;
  /** One for each key: Chromium never asks again about a certificate that it asked about once. */
  readonly #sessions = new Map<string | null, Promise<Session>>();
  #asked: Promise<ProfileAnswer> | undefined;
  #place: Place = { address: '', key: null };
  /** The page that comes back with the server. */
  #wanted = '';
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    needs: ServerScreensNeeds,
    readonly pause = AGAIN,
  ) {
    this.#needs = needs;
  }

  /** Opened by the owner. Gives back the answer that there is instead of a screen. */
  async open(name: ServerScreen): Promise<ProfileAnswer | undefined> {
    const answer = await this.#ask();
    const place = placeIn(answer);
    if (!place) return answer;
    // A server from before, or one that went back, is as it was: a page of the browser.
    if (place.address.startsWith('http:')) {
      this.#window?.destroy();
      await shell.openExternal(new URL(`/app/${name}`, place.address).href);
      return undefined;
    }
    const window = await this.#windowAt(place);
    const page = new URL(`/app/${name}`, place.address).href;
    // What the owner was at stays, unless another screen is asked for.
    if (this.#timer || !window.webContents.getURL().startsWith(page)) this.#load(page);
    this.#presence!.open();
    return undefined;
  }

  /** Whether these are the pages in the window. */
  has(contents: WebContents): boolean {
    return !!this.#window && !this.#window.isDestroyed() && this.#window.webContents === contents;
  }

  /** The window is open, and somebody was at it lately. */
  get inUse(): boolean {
    return !!this.#presence?.isOpen && this.#presence.unused < LEFT_ALONE;
  }

  get state(): WindowState {
    return this.#presence?.state ?? { open: false };
  }

  /** With the window of the app, when the owner wants them out of the way. */
  putAway(why: 'command'): void {
    if (this.#presence?.isOpen) this.#presence.putAway(why);
  }

  /** The time after which it is put away has changed. */
  look(): void {
    this.#presence?.look();
  }

  close(): void {
    this.#window?.destroy();
  }

  /** Once for whoever asks at the same time, and anew for the next one. */
  #ask() {
    return (this.#asked ??= this.#needs.ask().finally(() => (this.#asked = undefined)));
  }

  /** The window whose pages come from this server only. After a new key it is another one. */
  async #windowAt(place: Place): Promise<BrowserWindow> {
    const { key } = place;
    let pages = this.#sessions.get(key);
    if (!pages) this.#sessions.set(key, (pages = this.#prepared(key)));
    const its = await pages;
    this.#place = place;
    const before = this.#window;
    if (before?.webContents.session === its) return before;
    const window = this.#made(its);
    if (before) window.setBounds(before.getBounds());
    // It takes the place of the one that the owner has open, and no other comes up by itself.
    if (this.#presence?.isOpen) window.showInactive();
    this.#presence?.close();
    this.#window = window;
    this.#presence = new Presence(window, { ...this.#needs, signingIn: () => false });
    before?.destroy();
    return window;
  }

  async #prepared(key: string | null): Promise<Session> {
    // The name only keeps apart who is signed in where. What to trust is asked anew each time.
    const pages = session.fromPartition(`persist:server-${key?.slice(0, 16) ?? 'own'}`);
    pages.setCertificateVerifyProc(({ certificate }, done) => {
      if (key === null) done(-3);
      else done(keyOf(certificate) === key ? 0 : -2);
    });
    pages.setPermissionRequestHandler((_contents, _permission, done) => done(false));
    pages.setPermissionCheckHandler(() => false);
    pages.setSpellCheckerLanguages([]);
    pages.webRequest.onBeforeRequest(({ url }, done) => done({ cancel: !this.#ours(url) && !isNote(url) }));
    // The engine goes straight to the server, too.
    await pages.setProxy({ mode: 'direct' });
    return pages;
  }

  #ours(url: string): boolean {
    return URL.canParse(url) && new URL(url).origin === this.#place.address;
  }

  #made(pages: Session): BrowserWindow {
    const room = screen.getPrimaryDisplay().workAreaSize;
    const window = new BrowserWindow({
      title: say('{product} server', { product: PRODUCT_NAME }),
      width: Math.min(1280, room.width - 40),
      height: Math.min(860, room.height - 40),
      minWidth: 480,
      minHeight: 480,
      show: false,
      backgroundColor: background(),
      webPreferences: { session: pages, sandbox: true, contextIsolation: true, nodeIntegration: false, spellcheck: false },
    });
    window.on('page-title-updated', (event) => event.preventDefault());
    window.on('closed', () => {
      if (this.#window !== window) return;
      this.#presence?.close();
      clearTimeout(this.#timer);
      this.#window = this.#presence = this.#timer = undefined;
    });
    const { webContents: contents } = window;
    contents.on('input-event', (_event, input) => this.#presence?.input(input));
    contents.setWindowOpenHandler(({ url }) => {
      // The posts that the photos are from.
      if (/^https:\/\/(www\.)?instagram\.com\//.test(url)) void shell.openExternal(url);
      return { action: 'deny' };
    });
    for (const name of ['will-navigate', 'will-redirect'] as const) contents.on(name as 'will-navigate', (event) => this.#ours(event.url) || event.preventDefault());
    contents.on('did-fail-load', (_event, code, _words, url, isPage) => isPage && code !== ABORTED && !isNote(url) && this.#away(url));
    contents.on('render-process-gone', (_event, { reason }) => reason === 'clean-exit' || this.#away(this.#wanted));
    contents.on('did-navigate', (_event, url) => {
      if (isNote(url)) return;
      // Nothing leads back to the page that waited.
      if (this.#timer) {
        contents.navigationHistory.clear();
        this.#needs.noted('server_screen_back');
      }
      clearTimeout(this.#timer);
      this.#timer = undefined;
      this.#wanted = url;
    });
    contents.on('did-navigate-in-page', (_event, url, isPage) => isPage && (this.#wanted = url));
    return window;
  }

  #load(url: string) {
    this.#wanted = url;
    // What became of it is told by the events above.
    this.#window?.webContents.loadURL(url).catch(() => undefined);
  }

  /** The page comes back by itself once the server answers. */
  #away(url: string, says = waiting()) {
    if (!this.#window) return;
    if (!this.#timer) this.#needs.noted('server_screen_away');
    const { webContents } = this.#window;
    if (webContents.getURL() !== says) webContents.loadURL(says).catch(() => undefined);
    this.#wanted = url;
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => void this.#again(), this.pause);
  }

  async #again() {
    // Nobody waits for it behind a window that was put away.
    const place = this.#presence?.isOpen ? placeIn(await this.#ask()) : undefined;
    if (!this.#window) return;
    if (!place?.address.startsWith('https:')) return this.#away(this.#wanted, place ? wentBack() : waiting());
    await this.#windowAt(place);
    const { pathname, search } = new URL(this.#wanted);
    this.#load(new URL(pathname + search, place.address).href);
  }
}
