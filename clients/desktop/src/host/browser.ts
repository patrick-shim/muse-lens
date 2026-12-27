import { WebContentsView, screen } from 'electron';
import type { BrowserWindow, Session, WebContents, WebFrameMain } from 'electron';
import type { BrowserViewport, DesktopState } from './contracts';
import { AwakeLimit } from './awake-limit';
import {
  ClientFault,
  integer,
  ownershipDocument,
  username,
  type Request,
  type TraceInput,
} from './protocol';
import {
  NavigationRateLimitObserver,
  type NavigationNetworkObservation,
  type RateLimitResponse,
} from './rate-limit-response';
import { PaceFacts, type SlowDown } from './pace';

export function instagramURL(value: string): boolean {
  try {
    const u = new URL(value);
    return (
      u.protocol === 'https:' &&
      ['www.instagram.com', 'instagram.com'].includes(u.hostname) &&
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
  const url = v.includes('://') ? v : `https://www.instagram.com/${v.toLowerCase()}/`;
  if (!instagramURL(url) || (!v.includes('://') && !username(v.toLowerCase())))
    throw new ClientFault('configuration');
  return url;
}
export function publicAddress(value: string): string {
  try {
    const u = new URL(value);
    return instagramURL(value) ? u.origin + u.pathname : 'https://www.instagram.com/';
  } catch {
    return 'https://www.instagram.com/';
  }
}
function normalized(value: unknown): string {
  if (value === null || value === undefined) return '';
  const result = typeof value === 'string' ? value : JSON.stringify(value);
  if (result === undefined || Buffer.byteLength(result) >= 1_048_000)
    throw new ClientFault('protocol');
  return result;
}
/** Match the engine's canonical_url without accepting URL-normalized raw paths. */
function canonicalRoute(raw: string, observed: boolean): string | null {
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
      return `https://www.instagram.com/${first.toLowerCase()}/`;
    const code = parts[1];
    if (
      parts.length === 2 &&
      first !== undefined &&
      ['p', 'reel', 'tv'].includes(first) &&
      code !== undefined &&
      /^[A-Za-z0-9_-]{1,64}$/.test(code)
    )
      return `https://www.instagram.com/p/${code}/`;
    return null;
  } catch {
    return null;
  }
}
function sameRoute(observed: string, requested: string): boolean {
  const expected = canonicalRoute(requested, false);
  return expected !== null && canonicalRoute(observed, true) === expected;
}

interface BrowserCommandFacts {
  op: 'evaluate' | 'navigate' | 'reload';
  requestId: Request['id'];
  generation: Request['generation'];
  invocation: number;
  document: number;
  documentChanged: boolean;
  contentsDestroyed: boolean;
  frameDestroyed: boolean | null;
  frameDetached: boolean | null;
  loading: boolean | null;
  nativeError: number | null;
}
type BrowserCommandRejection = BrowserCommandFacts & {
  reason: 'execution_rejected' | 'load_rejected';
};
export type BrowserCommandFailure =
  | BrowserCommandRejection
  | (BrowserCommandFacts & {
      reason: 'load_pending_at_stop';
      op: 'navigate';
      pending: true;
      urlEmpty: boolean | null;
      requestedRouteMatch: boolean | null;
    })
  | (BrowserCommandFacts & {
      reason: 'navigation_incomplete';
      op: 'navigate';
      navigationStarted: boolean;
      conflictingStart: boolean;
      commitObserved: boolean;
      commitAdmitted: boolean;
      loadSettled: boolean;
      urlEmpty: boolean | null;
      requestedRouteMatch: boolean | null;
      frameLive: boolean | null;
      frameUrlEmpty: boolean | null;
      frameRequestedRouteMatch: boolean | null;
      httpStatus: number | null;
      requestedRouteKind: 'profile' | 'post' | 'other';
      network: NavigationNetworkObservation | null;
    });

function nativeBoolean(read: () => boolean): boolean | null {
  try {
    const value = read();
    return typeof value === 'boolean' ? value : null;
  } catch {
    return null;
  }
}
function liveFrame(frame: WebFrameMain): boolean {
  return (
    nativeBoolean(() => frame.isDestroyed()) === false &&
    nativeBoolean(() => frame.detached) === false
  );
}

function nativeLoadError(error: unknown): number | null {
  try {
    if (error === null || typeof error !== 'object') return null;
    // A native load failure owns an integer errno. Never inspect
    // its message, code or URL, or invoke an accessor supplied by another value.
    const value: unknown = Object.getOwnPropertyDescriptor(error, 'errno')?.value;
    return typeof value === 'number' &&
      Number.isInteger(value) &&
      value >= -2_147_483_648 &&
      value <= 2_147_483_647
      ? value
      : null;
  } catch {
    return null;
  }
}

/** The width that a page of Instagram fills with its menu and its photos side by side. */
const FULL_WIDTH = 1010;

/** One mounted remote view. Only the owned Rust pipe can evaluate browser scripts. */
export class BrowserHost {
  private view: WebContentsView;
  private page!: WebContents;
  private generation = 0;
  private open = false;
  private selectedProfile: string | null = null;
  private document = 0;
  private invocation = 0;
  private response: {
    contents: WebContents;
    document: number;
    invocation: number;
    generation: number;
    url: string;
    status: number;
  } | null = null;
  private rateLimitObserver: NavigationRateLimitObserver | null = null;
  private managedRateLimitDocument: number | null = null;
  private loadObservation: symbol | null = null;
  private pendingLoadObservation: (() => void) | null = null;
  private unsafe = false;
  private active: Promise<unknown> | null = null;
  private viewHasBounds = false;
  /** Who the page listens to. A page that is only watched is drawn smaller, so that it fills its place. */
  private handsOn = true;
  private viewport: BrowserViewport = { x: 240, y: 190, width: 1000, height: 720, visible: true };
  private requestsSent = 0;
  private readonly pace: PaceFacts;
  /** How many requests the pages have sent to Instagram since the app opened. Only the number. */
  get pageRequests(): number {
    return this.requestsSent;
  }
  /** The contents that showed a first page, and whether `draw` told that page its size. */
  private shown: WebContents | undefined;
  private drawn = false;
  private lastRoom: { width: number; height: number } | undefined;
  constructor(
    private readonly window: BrowserWindow,
    private readonly session: Session,
    private readonly changed: (patch: Partial<DesktopState['browser']>) => void,
    private readonly onTrace?: (input: TraceInput) => void,
    slowedDown: () => void = () => {},
  ) {
    this.session.setPermissionRequestHandler((_c, _p, cb) => cb(false));
    this.session.setPermissionCheckHandler(() => false);
    this.session.setDevicePermissionHandler(() => false);
    this.session.setDisplayMediaRequestHandler((_r, cb) => cb(null));
    this.session.on('will-download', (event) => event.preventDefault());
    const pages = {
      urls: [
        '*://*.instagram.com/*',
        'wss://*.instagram.com/*',
        '*://*.cdninstagram.com/*',
        '*://*.fbcdn.net/*',
      ],
    };
    // Counted when each one ends, because only then is it known whether the cache answered it.
    this.session.webRequest?.onBeforeRedirect(pages, ({ fromCache }) => {
      if (!fromCache) this.requestsSent++;
    });
    // Electron keeps one listener for each of these events.
    this.session.webRequest?.onCompleted(pages, (details) => {
      if (details.fromCache) return;
      this.pace.answered(details);
      this.requestsSent++;
    });
    this.session.webRequest?.onErrorOccurred(pages, (details) => {
      if (details.error === 'net::ERR_BLOCKED_BY_CLIENT') return;
      this.pace.unanswered(details);
      this.requestsSent++;
    });
    this.pace = new PaceFacts(this.session, slowedDown);
    this.view = this.create();
    this.window.contentView.addChildView(this.view);
    this.layout();
  }
  /** The last 429 of a page. The controller keeps it for the next time the app opens. */
  get lastSlowDown(): SlowDown | null {
    return this.pace.slowDown;
  }
  set lastSlowDown(value: SlowDown | null) {
    this.pace.slowDown = value;
  }
  /** Whether this computer finds the way to Instagram. Nothing is asked of Instagram for it. */
  online(): Promise<boolean> {
    return this.session.resolveHost('www.instagram.com').then(
      ({ endpoints }) => endpoints.length > 0,
      () => false,
    );
  }
  paceFacts(): Promise<string> {
    return this.pace.read(this.pageRequests);
  }
  /**
   * A view forgets a page that is gone, also when the window took it along, while the window
   * still tells its changes. The page is remembered here, so it can be asked whether it is.
   */
  get contents(): WebContents {
    return (this.page = (this.view.webContents as WebContents | undefined) ?? this.page);
  }
  get quarantined(): boolean {
    return this.unsafe;
  }
  rateLimitResponse(): RateLimitResponse | null {
    try {
      const response = this.response;
      const current = this.contents;
      if (
        !response ||
        response.contents !== current ||
        current.isDestroyed() ||
        this.unsafe ||
        response.invocation !== this.invocation ||
        response.generation !== this.generation ||
        response.document !== this.document ||
        this.managedRateLimitDocument !== this.document ||
        response.status !== 429 ||
        !instagramURL(response.url) ||
        current.getURL() !== response.url
      )
        return null;
      return this.rateLimitObserver?.response(response.url) ?? { source: 'unknown' };
    } catch {
      return null;
    }
  }
  private observeRateLimits(): void {
    try {
      this.rateLimitObserver = new NavigationRateLimitObserver(this.contents);
    } catch {
      // An unavailable diagnostic neither stops nor relaunches the browser.
      this.rateLimitObserver = null;
    }
  }
  private traceCommand(
    request: Request,
    event: TraceInput['event'],
    level: TraceInput['level'],
    facts: TraceInput['facts'],
    duration?: number,
  ): void {
    if (!this.onTrace) return;
    try {
      const contents = this.contents;
      const loading = contents.isDestroyed()
        ? null
        : nativeBoolean(() => contents.isLoadingMainFrame());
      const response = this.response;
      this.onTrace({
        v: 1,
        type: 'trace',
        stage: 'browser',
        event,
        level,
        context: {
          request_id: request.id,
          generation: request.generation,
          document: this.document,
          invocation: this.invocation,
        },
        facts: {
          operation: request.op,
          quarantined: this.unsafe,
          ...(loading === null ? {} : { native_loading: loading }),
          ...(response?.contents === contents && response.document === this.document
            ? { http_status: response.status }
            : {}),
          ...facts,
        },
        ...(duration === undefined
          ? {}
          : { duration_ms: Math.max(0, Math.min(86400000, Math.round(duration))) }),
      });
    } catch {
      /* Diagnostics never change browser ownership or outcome. */
    }
  }
  private create(): WebContentsView {
    const view = new WebContentsView({
      webPreferences: {
        session: this.session,
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false,
        nodeIntegrationInWorker: false,
        webviewTag: false,
        webSecurity: true,
        allowRunningInsecureContent: false,
        backgroundThrottling: false,
      },
    });
    const c = view.webContents;
    c.on('before-mouse-event', (event) => {
      if (!this.handsOn) event.preventDefault();
    });
    c.on('before-input-event', (event) => {
      if (!this.handsOn) event.preventDefault();
    });
    c.setWindowOpenHandler(() => ({ action: 'deny' }));
    c.on('will-frame-navigate', (event) => {
      if (event.isMainFrame && !instagramURL(event.url)) event.preventDefault();
    });
    c.on('will-redirect', (event) => {
      if (event.isMainFrame && !instagramURL(event.url)) event.preventDefault();
    });
    c.on('will-attach-webview', (event) => event.preventDefault());
    c.setBackgroundThrottling(false);
    c.on('did-start-navigation', (details) => {
      if (c === this.contents && details.isMainFrame && !details.isSameDocument)
        this.forgetResponse();
    });
    c.on('did-finish-load', () => {
      if (c.isDestroyed() || c !== this.contents) return;
      c.setBackgroundThrottling(false);
      this.changed({
        loading: false,
        address: publicAddress(c.getURL()),
        canGoBack: c.navigationHistory.canGoBack(),
        message:
          this.response?.status === 429
            ? 'Instagram page reported HTTP 429'
            : 'Instagram is ready',
      });
      const epoch = this.document;
      void c
        .executeJavaScript('document.visibilityState', false)
        .then((value) => {
          if (
            !c.isDestroyed() &&
            c === this.contents &&
            epoch === this.document &&
            (value === 'hidden' || value === 'visible')
          )
            this.changed({ visibility: value });
        })
        .catch(() => undefined);
    });
    c.on('did-start-loading', () => this.changed({ loading: true, message: 'Loading Instagram' }));
    c.on('did-stop-loading', () => {
      if (!c.isDestroyed())
        this.changed({ loading: false, canGoBack: c.navigationHistory.canGoBack() });
    });
    c.on('did-navigate', (_event, url, httpResponseCode) => {
      if (c !== this.contents) return;
      this.shown = c;
      this.drawn = false;
      this.draw();
      this.fit();
      this.pace.page(url, !this.open);
      this.document++;
      this.response =
        Number.isInteger(httpResponseCode) && httpResponseCode >= 100 && httpResponseCode <= 599
          ? {
              contents: c,
              document: this.document,
              invocation: this.invocation,
              generation: this.generation,
              url,
              status: httpResponseCode,
            }
          : null;
      this.changed({ address: publicAddress(url) });
    });
    c.on('did-navigate-in-page', (_event, url, main) => {
      if (main && c === this.contents) {
        this.managedRateLimitDocument = null;
        this.pace.page(url, !this.open);
        this.changed({ address: publicAddress(url) });
      }
    });
    c.on('input-event', (_event, input) => {
      if (c === this.contents && ['mouseWheel', 'gestureScrollBegin'].includes(input.type))
        this.pace.scrolled(c.getURL());
    });
    c.on('render-process-gone', () => {
      if (c !== this.contents) return;
      this.document++;
      this.forgetResponse();
      this.changed({ loading: false, message: 'Browser interrupted; recovery is preserved' });
    });
    return view;
  }
  private forgetResponse(): void {
    this.response = null;
    this.managedRateLimitDocument = null;
  }
  private drawing: ReturnType<typeof setInterval> | null = null;
  /**
   * A minimized or closed window is drawn about once a second, and a page that waits for a
   * frame before it shows more waits with it. Asking for a picture of one dot keeps the frames
   * coming. It has to begin before the window goes away, so it lasts as long as the work.
   */
  private keepDrawing(on: boolean): void {
    if (this.drawing) clearInterval(this.drawing);
    this.drawing = null;
    if (!on) return;
    this.drawing = setInterval(() => {
      if (this.contents.isDestroyed()) return;
      void this.contents
        .capturePage?.({ x: 0, y: 0, width: 1, height: 1 }, { stayHidden: true })
        .catch(() => undefined);
    }, 100);
    this.drawing.unref?.();
  }
  beginInvocation(): void {
    if (this.active || this.unsafe) throw new ClientFault('busy');
    this.pendingLoadObservation = null;
    this.contents.stop();
    this.open = false;
    this.selectedProfile = null;
    this.generation = 0;
    this.invocation++;
    this.managedRateLimitDocument = null;
    this.rateLimitObserver?.close();
    this.observeRateLimits();
    this.keepDrawing(true);
  }
  async endInvocation(): Promise<void> {
    if (this.active) await this.active.catch(() => undefined);
    this.capturePendingLoadStop();
    this.keepDrawing(false);
    this.open = false;
    this.selectedProfile = null;
    this.rateLimitObserver?.close();
    this.rateLimitObserver = null;
    this.managedRateLimitDocument = null;
    if (!this.contents.isDestroyed()) this.contents.stop();
  }
  private capturePendingLoadStop(): void {
    const observe = this.pendingLoadObservation;
    this.pendingLoadObservation = null;
    observe?.();
  }
  /**
   * The room inside the window. Windows gives a minimized window none, though a collection goes on
   * in it, so there the last one counts, or that of the whole window when it never had one.
   */
  private room(): { width: number; height: number } {
    const { width, height } = this.window.getContentBounds();
    if (this.window.isMinimized() && (width < 1 || height < 1)) return this.lastRoom ?? this.window.getNormalBounds();
    return (this.lastRoom = { width, height });
  }
  setViewport(value: BrowserViewport): boolean {
    if (this.window.isDestroyed()) return false;
    const b = this.room();
    if (
      ![value.x, value.y, value.width, value.height].every(Number.isFinite) ||
      typeof value.visible !== 'boolean' ||
      value.x < 0 ||
      value.y < 0 ||
      value.width < 1 ||
      value.height < 1
    )
      throw new ClientFault('protocol');
    // A hidden slot may have no fresh positive rectangle after resize. Accept
    // the hide without accepting its geometry or replacing the desired cache.
    if (!value.visible) {
      this.viewport = { ...this.viewport, visible: false };
      this.layout();
      return true;
    }
    // The renderer may still report the previous window size; request a fresh read.
    if (value.x + value.width > b.width + 2 || value.y + value.height > b.height + 2) return false;
    // A fresh visible slot report is authoritative even while minimized.
    this.viewport = {
      x: Math.round(value.x),
      y: Math.round(value.y),
      width: Math.round(value.width),
      height: Math.round(value.height),
      visible: true,
    };
    this.layout(true);
    return true;
  }
  layout(freshViewport = false): void {
    if (this.window.isDestroyed() || this.contents.isDestroyed()) return;
    const b = this.room();
    // Native resize can precede the next acknowledged React measurement. Clip
    // drawing only; retain the validated desired rectangle for grow/restore.
    const width = Math.min(this.viewport.width, Math.max(0, Math.floor(b.width) - this.viewport.x));
    const height = Math.min(
      this.viewport.height,
      Math.max(0, Math.floor(b.height) - this.viewport.y),
    );
    const drawable = width > 0 && height > 0;
    // A replacement starts without native bounds. Initialize it once even
    // while minimized. Native presentation events retain existing bounds; only a
    // newly validated, visible React slot may change an initialized hidden view.
    if (
      drawable &&
      (!this.window.isMinimized() ||
        !this.viewHasBounds ||
        (freshViewport && this.viewport.visible))
    ) {
      this.view.setBounds({
        x: this.viewport.x,
        y: this.viewport.y,
        width,
        height,
      });
      this.viewHasBounds = true;
    }
    this.draw();
    this.fit();
    this.view.setVisible(this.viewport.visible && drawable);
    this.contents.setBackgroundThrottling(false);
  }
  /**
   * In a minimized window of Windows a page gets no size from its view, and a new one stays empty.
   * It is told the size that its view has, and nothing else about this computer: the screen, its
   * scale and the place of the window stay the real ones. Every new address forgets it.
   */
  private draw(): void {
    const c = this.contents;
    // Electron ends the whole app when a view without a living page is told a size.
    if (c !== this.shown || c.isDestroyed() || c.isCrashed()) return;
    const { x, y, width, height } = this.view.getBounds();
    const sizeless = this.window.isMinimized() && this.window.getContentBounds().width < 1;
    if (sizeless && width > 0 && height > 0) {
      const place = this.window.getNormalBounds();
      c.enableDeviceEmulation({
        screenPosition: 'desktop',
        screenSize: screen.getDisplayMatching(place).size,
        viewPosition: { x: place.x + x, y: place.y + y },
        deviceScaleFactor: 0,
        viewSize: { width, height },
        scale: 1,
      });
      this.drawn = true;
    } else if (this.drawn) {
      c.disableDeviceEmulation();
      this.drawn = false;
    }
  }
  /** Watching must not disturb the work: the page then takes no click, scroll or key. */
  setHandsOn(on: boolean): void {
    if (this.handsOn === on) return;
    this.handsOn = on;
    this.fit();
  }
  private fit(): void {
    const c = this.contents;
    if (c.isDestroyed()) return;
    const { width } = this.view.getBounds();
    const scale = this.handsOn || width < 1 ? 1 : Math.min(1, Math.max(0.4, width / FULL_WIDTH));
    // The page keeps its scale until the next change, also over a new address.
    if (Math.abs(c.getZoomFactor() - scale) > 0.01) c.setZoomFactor(scale);
  }
  /**
   * Nobody knows whether the last action still happens, so its page has to end first. A page whose
   * program has not begun, or never tells its end, is given up with its view for a new one. So
   * the browser stays locked only while this waits, or when not even that can be done.
   */
  private async uncertain(): Promise<void> {
    this.unsafe = true;
    const c = this.contents;
    // A page that already ended runs nothing, and does not tell its end twice.
    if (c.isDestroyed() || c.isCrashed()) {
      this.unsafe = false;
      return;
    }
    /** Whether `event` came within so many milliseconds. */
    const tells = (event: 'render-process-gone' | 'destroyed', within: number): Promise<boolean> =>
      new Promise((resolve) => {
        const came = (): void => {
          clearTimeout(timer);
          resolve(true);
        };
        const timer = setTimeout(() => {
          c.removeListener(event as 'destroyed', came);
          resolve(false);
        }, within);
        c.once(event as 'destroyed', came);
      });
    try {
      // Before its first page a view has no program, and ending none tells nothing.
      const gone = c.getOSProcessId() === 0 ? false : tells('render-process-gone', 2500);
      c.forcefullyCrashRenderer();
      if (await gone) this.unsafe = false;
    } catch {
      /* It is given up below. */
    }
    if (!this.unsafe || this.window.isDestroyed()) return;
    try {
      // Electron ends a closed page a moment later.
      const gone = tells('destroyed', 2500);
      this.renew();
      if ((await gone) || c.isDestroyed()) this.unsafe = false;
    } catch {
      /* Keep manual work quarantined until process exit. */
    }
  }
  private async bounded<T>(
    promise: Promise<T>,
    seconds: number,
    signal: AbortSignal,
    mutation: boolean,
    rejected?: (error: unknown) => void,
    beforeInterrupt?: () => void,
  ): Promise<T> {
    if (signal.aborted) throw new ClientFault('cancelled');
    let acknowledged = false,
      limit: AwakeLimit | undefined,
      abort: () => void = () => undefined;
    const interrupted = new Promise<never>((_resolve, reject) => {
      abort = () => reject(new ClientFault('cancelled'));
      signal.addEventListener('abort', abort, { once: true });
      limit = new AwakeLimit(seconds * 1000, () => reject(new ClientFault('timeout')));
    });
    try {
      const value = await Promise.race([
        promise.then((value) => {
          acknowledged = true;
          return value;
        }),
        interrupted,
      ]);
      if (signal.aborted) throw new ClientFault('cancelled');
      return value;
    } catch (error: unknown) {
      if (error instanceof ClientFault && ['timeout', 'cancelled'].includes(error.code)) {
        try {
          beforeInterrupt?.();
        } catch {
          /* Closed diagnostics cannot change the interruption or quarantine. */
        }
      }
      if (!(error instanceof ClientFault)) {
        try {
          rejected?.(error);
        } catch {
          /* Observation cannot replace the original failure or its fuse. */
        }
      }
      if (mutation && !acknowledged) await this.uncertain();
      throw error instanceof ClientFault ? error : new ClientFault('navigation_failed');
    } finally {
      limit?.clear();
      signal.removeEventListener('abort', abort);
    }
  }
  private replace(): void {
    if (this.unsafe) throw new ClientFault('unavailable');
    this.renew();
  }
  /** A new view and page in the place of the old ones, which are gone afterwards. */
  private renew(): void {
    this.forgetResponse();
    this.pendingLoadObservation = null;
    this.rateLimitObserver?.close();
    this.rateLimitObserver = null;
    const [old, page] = [this.view, this.contents];
    this.window.contentView.removeChildView(old);
    if (!page.isDestroyed()) page.close();
    this.view = this.create();
    this.viewHasBounds = false;
    this.window.contentView.addChildView(this.view);
    this.document++;
    if (this.open) this.observeRateLimits();
    this.layout();
  }
  async handle(
    r: Request,
    signal: AbortSignal,
    onFailure?: (facts: BrowserCommandFailure) => void,
  ): Promise<string> {
    if (this.active) {
      this.traceCommand(r, 'refuse', 'warning', { reason: 'busy', acknowledged: false });
      throw new ClientFault('busy');
    }
    const began = performance.now(),
      document = this.document;
    this.traceCommand(r, 'begin', 'info', { budget_ms: Math.round(r.timeout * 1000) });
    const operation = this.execute(r, signal, onFailure);
    this.active = operation;
    try {
      const result = await operation;
      this.traceCommand(
        r,
        'end',
        'info',
        { outcome: 'accepted', acknowledged: true, document_changed: document !== this.document },
        performance.now() - began,
      );
      return result;
    } catch (error) {
      const code = error instanceof ClientFault ? error.code : 'unclassified';
      const reason = [
        'protocol',
        'busy',
        'cancelled',
        'timeout',
        'navigation_failed',
        'stale_session',
        'unavailable',
        'configuration',
      ].includes(code)
        ? code
        : 'unclassified';
      this.traceCommand(
        r,
        'fail',
        'warning',
        { reason, acknowledged: false, document_changed: document !== this.document },
        performance.now() - began,
      );
      throw error;
    } finally {
      if (this.active === operation) this.active = null;
    }
  }
  private async execute(
    r: Request,
    signal: AbortSignal,
    onFailure?: (facts: BrowserCommandFailure) => void,
  ): Promise<string> {
    if (r.op === 'begin') {
      if (this.open || r.generation !== this.generation + 1) throw new ClientFault('stale_session');
      this.generation = r.generation;
      this.selectedProfile = String(r.args['profile']);
      this.open = true;
      return 'ready';
    }
    if (r.op === 'replace') {
      if (
        !this.open ||
        r.generation !== this.generation + 1 ||
        r.args['previous_generation'] !== this.generation
      )
        throw new ClientFault('stale_session');
      this.replace();
      this.generation = r.generation;
      return 'replaced';
    }
    if (!this.open || r.generation !== this.generation) throw new ClientFault('stale_session');
    if (r.op === 'close') {
      this.capturePendingLoadStop();
      this.contents.stop();
      this.open = false;
      this.selectedProfile = null;
      return 'closed';
    }
    if (signal.aborted) throw new ClientFault('cancelled');
    if (this.unsafe) throw new ClientFault('unavailable');
    const c = this.contents,
      epoch = this.document,
      invocation = this.invocation,
      requestId = r.id,
      generation = r.generation,
      op = r.op;
    const failure = (
      reason: BrowserCommandRejection['reason'],
      frame: WebFrameMain | null,
      nativeError: number | null = null,
    ): void => {
      this.traceCommand(r, 'fail', 'warning', {
        reason,
        stale_context:
          c !== this.contents ||
          !this.open ||
          generation !== this.generation ||
          invocation !== this.invocation,
        document_changed: epoch !== this.document,
        ...(nativeError === null ? {} : { native_error: nativeError }),
      });
      if (
        !onFailure ||
        signal.aborted ||
        c !== this.contents ||
        !this.open ||
        generation !== this.generation ||
        invocation !== this.invocation ||
        (op !== 'evaluate' && op !== 'navigate' && op !== 'reload')
      )
        return;
      try {
        const contentsDestroyed = c.isDestroyed();
        onFailure({
          reason,
          op,
          requestId,
          generation,
          invocation,
          document: epoch,
          documentChanged: epoch !== this.document,
          contentsDestroyed,
          frameDestroyed: frame ? nativeBoolean(() => frame.isDestroyed()) : null,
          frameDetached: frame ? nativeBoolean(() => frame.detached) : null,
          loading: contentsDestroyed ? null : nativeBoolean(() => c.isLoadingMainFrame()),
          nativeError,
        });
      } catch {
        /* Observation cannot change the command outcome. */
      }
    };
    if (r.op === 'evaluate') {
      const script = String(r.args['script']);
      const expires = Date.now() + Math.floor(r.timeout * 1000);
      const binding = Object.hasOwn(r.args, 'ownership_document')
        ? ownershipDocument(r.args['ownership_document'])
        : null;
      const unavailable = 'ownership_document_unavailable';
      const response = this.response;
      if (binding?.entry === 'membership_check')
        await this.bounded(
          this.rateLimitObserver?.captureCommittedFrame(binding.url) ?? Promise.resolve(),
          r.timeout,
          signal,
          false,
        );
      let frameIdentity: { processId: number; routingId: number } | null = null;
      let navigated = false;
      const starting = (details: { isMainFrame: boolean }): void => {
        if (details.isMainFrame) navigated = true;
      };
      const moved = (_event: unknown, _url: string, main: boolean): void => {
        if (main) navigated = true;
      };
      const current = (): boolean => {
        if (!binding) return true;
        try {
          const documentMatches =
            !navigated &&
            !signal.aborted &&
            this.open &&
            !this.unsafe &&
            this.contents === c &&
            !c.isDestroyed() &&
            this.generation === generation &&
            this.invocation === invocation &&
            this.document === epoch &&
            this.selectedProfile === binding.profile &&
            this.response === response &&
            response?.contents === c &&
            response.document === epoch &&
            response.invocation === invocation &&
            response.generation === generation &&
            (response.status === 200 ||
              (binding.entry === 'membership_check' && [404, 410].includes(response.status))) &&
            (binding.entry !== 'membership_check' ||
              this.rateLimitObserver?.response(binding.url, response.status).source ===
                'network') &&
            (response.url === binding.url ||
              (binding.entry === 'profile_link' &&
                response.url === `https://www.instagram.com/${binding.profile}/`)) &&
            c.getURL() === binding.url;
          if (!documentMatches) return false;
          const observed = c.mainFrame;
          return (
            liveFrame(observed) &&
            observed.url === binding.url &&
            (frameIdentity === null ||
              (frameIdentity.processId === observed.processId &&
                frameIdentity.routingId === observed.routingId))
          );
        } catch {
          return false;
        }
      };
      // The whole-page wrapper waits for did-stop-loading. Readiness must run
      // against the actual current frame while a navigation is still loading.
      let frame: WebFrameMain | null = null;
      let evaluation: Promise<unknown>;
      try {
        if (!current()) return unavailable;
        frame = c.mainFrame;
        // An earlier timed-out operation can have terminated this renderer.
        // Refuse before dispatch; there is no new uncertain script to crash.
        if (!liveFrame(frame)) throw new ClientFault('navigation_failed');
        // A virgin idle frame has no committed document that can execute this read.
        if (c.getURL() === '' && frame.url === '' && !c.isLoadingMainFrame())
          throw new ClientFault('navigation_failed');
        if (binding) {
          const { processId, routingId } = frame;
          if (!integer(processId) || !integer(routingId)) return unavailable;
          frameIdentity = { processId, routingId };
          if (!current()) return unavailable;
          c.on('did-start-navigation', starting);
          c.on('did-navigate-in-page', moved);
        }
        // A block keeps the deadline local and preserves the script's completion value.
        const body = binding
          ? `if(location.href!==${JSON.stringify(binding.url)}||document.readyState==='loading'){${JSON.stringify(unavailable)}}else{\n${binding.entry === 'membership_check' ? `const muselensMembershipResponseStatus = ${response!.status};\n` : ''}${script}\n}`
          : script;
        evaluation = frame.executeJavaScript(
          `{\nconst muselensBrowserOperationDeadlineUnixMs = ${expires};
if(Date.now()>muselensBrowserOperationDeadlineUnixMs)throw new Error('expired');\n${body}\n}`,
          false,
        );
      } catch (error: unknown) {
        if (binding) {
          c.removeListener('did-start-navigation', starting);
          c.removeListener('did-navigate-in-page', moved);
        }
        failure('execution_rejected', frame);
        throw error;
      }
      try {
        const result = await this.bounded(evaluation, r.timeout, signal, true, () =>
          failure('execution_rejected', frame),
        );
        if (c !== this.contents) throw new ClientFault('stale_session');
        if (!current()) return unavailable;
        return normalized(result);
      } finally {
        if (binding) {
          c.removeListener('did-start-navigation', starting);
          c.removeListener('did-navigate-in-page', moved);
        }
      }
    }
    if (r.op === 'navigate') {
      const observation = Symbol();
      this.loadObservation = observation;
      const url = String(r.args['url']);
      this.rateLimitObserver?.watch(url);
      const directPost =
        canonicalRoute(url, false) === url && url.startsWith('https://www.instagram.com/p/');
      const requestedRoute = canonicalRoute(url, false);
      const requestedRouteKind =
        requestedRoute === null
          ? 'other'
          : requestedRoute.startsWith('https://www.instagram.com/p/')
            ? 'post'
            : 'profile';
      // A retained page remains executable until the new main document commits.
      // Readiness may run before subresources finish, but never on that old page.
      let started = false;
      let conflictingStart = false;
      let commitObserved = false;
      let loadSettled = false;
      let interruptionCaptured = false;
      let committed: number | null = null;
      let committedRoute: string | null = null;
      let complete: () => void = () => undefined;
      let rejectCommit: (error: unknown) => void = () => undefined;
      const freshDocument = new Promise<void>((resolve, reject) => {
        complete = resolve;
        rejectCommit = reject;
      });
      const current = (): boolean =>
        c === this.contents &&
        this.open &&
        generation === this.generation &&
        invocation === this.invocation &&
        this.loadObservation === observation;
      const start = (details: {
        isMainFrame: boolean;
        isSameDocument: boolean;
        url: string;
      }): void => {
        if (!details.isMainFrame || details.isSameDocument || !current()) return;
        if (started || details.url !== url) conflictingStart = true;
        else started = true;
      };
      const commit = (_event: unknown, observed: string): void => {
        if (current()) commitObserved = true;
        if (
          !current() ||
          !started ||
          conflictingStart ||
          this.document <= epoch ||
          c.isDestroyed() ||
          !instagramURL(observed) ||
          c.getURL() !== observed
        )
          return;
        // Fresh redirects remain readable for the native login/restriction probe.
        // Only native readiness/ownership can admit the requested profile/media.
        committed = this.document;
        committedRoute = observed;
        complete();
      };
      // Take native predicates before the timeout fuse changes the document or frame.
      // No DOM execution, extra request, raw URL, response body or exception is observed.
      const incomplete = (): void => {
        if (interruptionCaptured || !onFailure || !current()) return;
        interruptionCaptured = true;
        try {
          const contentsDestroyed = c.isDestroyed();
          let urlEmpty: boolean | null = null,
            requestedRouteMatch: boolean | null = null,
            frameDestroyed: boolean | null = null,
            frameDetached: boolean | null = null,
            frameLive: boolean | null = null,
            frameUrlEmpty: boolean | null = null,
            frameRequestedRouteMatch: boolean | null = null;
          if (!contentsDestroyed) {
            try {
              const observed = c.getURL();
              urlEmpty = observed === '';
              requestedRouteMatch = sameRoute(observed, url);
            } catch {
              /* Unavailable public native facts stay unknown. */
            }
            try {
              const frame = c.mainFrame;
              frameDestroyed = nativeBoolean(() => frame.isDestroyed());
              frameDetached = nativeBoolean(() => frame.detached);
              frameLive =
                frameDestroyed === null || frameDetached === null
                  ? null
                  : !frameDestroyed && !frameDetached;
              const observed = frame.url;
              frameUrlEmpty = observed === '';
              frameRequestedRouteMatch = sameRoute(observed, url);
            } catch {
              /* The frame may have detached independently. */
            }
          }
          const response = this.response;
          const httpStatus =
            response?.contents === c &&
            response.document === this.document &&
            response.invocation === invocation &&
            response.generation === generation
              ? response.status
              : null;
          let network: NavigationNetworkObservation | null = null;
          try {
            network = this.rateLimitObserver?.pending(url) ?? null;
          } catch {
            /* An optional observer cannot hide the existing native failure facts. */
          }
          onFailure({
            reason: 'navigation_incomplete',
            op: 'navigate',
            requestId,
            generation,
            invocation,
            document: epoch,
            documentChanged: epoch !== this.document,
            contentsDestroyed,
            frameDestroyed,
            frameDetached,
            loading: contentsDestroyed ? null : nativeBoolean(() => c.isLoadingMainFrame()),
            nativeError: null,
            navigationStarted: started,
            conflictingStart,
            commitObserved,
            commitAdmitted: committed !== null,
            loadSettled,
            urlEmpty,
            requestedRouteMatch,
            frameLive,
            frameUrlEmpty,
            frameRequestedRouteMatch,
            httpStatus,
            requestedRouteKind,
            network,
          });
        } catch {
          /* Observation cannot replace the interruption or its fuse. */
        }
      };
      c.on('did-start-navigation', start);
      c.on('did-navigate', commit);
      try {
        const load = c.loadURL(url);
        const pending = (): void => {
          if (
            !onFailure ||
            signal.aborted ||
            c !== this.contents ||
            !this.open ||
            generation !== this.generation ||
            invocation !== this.invocation ||
            this.loadObservation !== observation
          )
            return;
          try {
            const contentsDestroyed = c.isDestroyed();
            let urlEmpty: boolean | null = null,
              requestedRouteMatch: boolean | null = null;
            if (!contentsDestroyed) {
              try {
                const observed = c.getURL();
                urlEmpty = observed === '';
                requestedRouteMatch = sameRoute(observed, url);
              } catch {
                /* Unavailable native facts remain unknown. */
              }
            }
            onFailure({
              reason: 'load_pending_at_stop',
              op: 'navigate',
              requestId,
              generation,
              invocation,
              document: epoch,
              documentChanged: epoch !== this.document,
              contentsDestroyed,
              frameDestroyed: null,
              frameDetached: null,
              loading: contentsDestroyed ? null : nativeBoolean(() => c.isLoadingMainFrame()),
              nativeError: null,
              pending: true,
              urlEmpty,
              requestedRouteMatch,
            });
          } catch {
            /* Observation cannot change settlement or native stop. */
          }
        };
        this.pendingLoadObservation = pending;
        const settled = (): void => {
          loadSettled = true;
          if (this.pendingLoadObservation === pending) this.pendingLoadObservation = null;
        };
        void load.then(settled, (error: unknown) => {
          settled();
          rejectCommit(error);
          if (
            c === this.contents &&
            this.open &&
            r.generation === this.generation &&
            invocation === this.invocation
          ) {
            if (this.loadObservation === observation)
              failure('load_rejected', null, nativeLoadError(error));
            this.changed({
              loading: false,
              message: 'Page navigation did not finish; check Instagram',
            });
          }
        });
        await this.bounded(freshDocument, r.timeout, signal, true, undefined, incomplete);
        if (
          !current() ||
          !started ||
          conflictingStart ||
          committed === null ||
          this.document !== committed ||
          c.isDestroyed() ||
          c.getURL() !== committedRoute
        )
          throw new ClientFault('stale_session');
        if (this.response?.status === 429) {
          this.managedRateLimitDocument = committed;
          void this.rateLimitObserver?.captureCommittedFrame(this.response.url);
        }
        if (directPost && committedRoute !== url) {
          // Leave the committed redirect available for native login or
          // restriction classification without acknowledging it as this post.
          this.traceCommand(r, 'refuse', 'warning', {
            reason: 'wrong_route',
            acknowledged: false,
            document_changed: true,
          });
          throw new ClientFault('post_route_refused');
        }
        this.traceCommand(r, 'decision', 'info', {
          reason: 'fresh_document',
          acknowledged: true,
          document_changed: true,
          route_matches: committedRoute !== null && sameRoute(committedRoute, url),
          complete: !c.isLoadingMainFrame(),
        });
        return 'started';
      } finally {
        c.removeListener('did-start-navigation', start);
        c.removeListener('did-navigate', commit);
      }
    }
    if (r.op === 'reload') {
      const url = String(r.args['url']);
      const observed = c.getURL();
      if (!sameRoute(observed, url)) throw new ClientFault('navigation_failed');
      const frame = c.mainFrame;
      if (!liveFrame(frame)) {
        failure('execution_rejected', frame);
        throw new ClientFault('navigation_failed');
      }
      const observation = Symbol();
      this.loadObservation = observation;
      this.pendingLoadObservation = null;
      this.rateLimitObserver?.watch(url);
      let started = false;
      let complete: () => void = () => undefined;
      let reject: (error: unknown) => void = () => undefined;
      const loaded = new Promise<void>((resolve, refuse) => {
        complete = resolve;
        reject = refuse;
      });
      const start = (details: {
        isMainFrame: boolean;
        isSameDocument: boolean;
        url: string;
      }): void => {
        if (!details.isMainFrame || details.isSameDocument) return;
        if (started || !sameRoute(details.url, url)) {
          reject(new ClientFault('navigation_failed'));
          return;
        }
        started = true;
      };
      const finished = (): void => {
        if (started && this.document > epoch) complete();
      };
      const failed = (
        _event: unknown,
        code: number,
        _description: string,
        _url: string,
        main: boolean,
      ): void => {
        if (started && main) reject({ errno: code });
      };
      const gone = (): void => reject(new ClientFault('navigation_failed'));
      c.on('did-start-navigation', start);
      c.on('did-finish-load', finished);
      c.on('did-fail-load', failed);
      c.on('destroyed', gone);
      c.on('render-process-gone', gone);
      const dispatch = async (): Promise<void> => {
        const expires = Date.now() + Math.floor(r.timeout * 1000);
        // Equal-final-URL replacement can retain a SPA profile's document history.
        // Change only this owned post entry's display URL, preserving opaque
        // state, before the same mandatory fresh canonical navigation. The tag
        // establishes no media ordinal and never changes a profile reload.
        const entryAlias =
          observed === url &&
          canonicalRoute(url, false) === url &&
          url.startsWith('https://www.instagram.com/p/')
            ? `${url}?img_index=1`
            : null;
        const pretag =
          entryAlias === null
            ? ''
            : `history.replaceState(history.state,'',${JSON.stringify(entryAlias)});\nif(Date.now()>${expires}||location.href!==${JSON.stringify(entryAlias)})throw new Error('stale');\n`;
        const acknowledgement = await frame.executeJavaScript(
          `if(Date.now()>${expires}||location.href!==${JSON.stringify(observed)})throw new Error('stale');\n${pretag}location.replace(${JSON.stringify(url)});'reload_started'`,
          false,
        );
        if (acknowledgement !== 'reload_started') throw new ClientFault('navigation_failed');
      };
      try {
        await this.bounded(Promise.all([dispatch(), loaded]), r.timeout, signal, true, (error) => {
          if (this.loadObservation === observation)
            failure('load_rejected', null, nativeLoadError(error));
        });
        if (
          c !== this.contents ||
          !this.open ||
          generation !== this.generation ||
          invocation !== this.invocation ||
          this.document <= epoch ||
          !sameRoute(c.getURL(), url)
        )
          throw new ClientFault('navigation_failed');
        if (this.response?.status === 429) {
          this.managedRateLimitDocument = this.document;
          void this.rateLimitObserver?.captureCommittedFrame(this.response.url);
        }
        return 'reload_scheduled';
      } finally {
        c.removeListener('did-start-navigation', start);
        c.removeListener('did-finish-load', finished);
        c.removeListener('did-fail-load', failed);
        c.removeListener('destroyed', gone);
        c.removeListener('render-process-gone', gone);
      }
    }
    throw new ClientFault('protocol');
  }
  async navigate(address: string): Promise<void> {
    if (this.open || this.active || this.unsafe) throw new ClientFault('busy');
    const url = addressURL(address);
    this.changed({ loading: true, address: publicAddress(url), message: 'Opening Instagram' });
    await this.bounded(this.contents.loadURL(url), 35, new AbortController().signal, true);
  }
  async switchInstagramAccount(): Promise<void> {
    if (this.open || this.active || this.unsafe) throw new ClientFault('busy');
    const signIn = 'https://www.instagram.com/accounts/login/';
    // Close the old page before removing cookies it could otherwise recreate.
    this.replace();
    this.changed({
      address: signIn,
      canGoBack: false,
      loading: true,
      visibility: 'unknown',
      message: 'Signing out of Instagram in MuseLens',
    });
    const task = (async () => {
      try {
        await this.session.clearData({
          origins: ['https://www.instagram.com'],
          dataTypes: ['cookies'],
          originMatchingMode: 'origin-in-all-contexts',
        });
        await this.session.cookies.flushStore();
      } catch {
        this.changed({
          message: 'Instagram sign-out did not complete. Try switching accounts again.',
        });
        throw new ClientFault('account_switch_failed');
      }
      await this.bounded(this.contents.loadURL(signIn), 35, new AbortController().signal, true);
      this.changed({ message: 'Sign in to Instagram with the account you want to use' });
    })();
    this.active = task;
    try {
      await task;
    } finally {
      if (this.active === task) this.active = null;
      this.changed({ loading: false });
    }
  }
  dispose(): void {
    this.keepDrawing(false);
    this.rateLimitObserver?.close();
    this.rateLimitObserver = null;
    this.managedRateLimitDocument = null;
    if (!this.contents.isDestroyed()) this.contents.close();
  }
}
