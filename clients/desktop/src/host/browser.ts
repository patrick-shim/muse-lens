import type { BrowserWindow, Session, WebContents, WebFrameMain } from 'electron';
import type { BrowserViewport, DesktopState } from './contracts';
import { AwakeLimit } from './awake-limit';
import { addressURL, instagramURL, publicAddress } from './addresses';
import { forOwner, HOME, HOST, LOADED, ORIGIN, SIGN_IN, siteOf } from './instagram';
import { isBlank, LonePage, WindowPage, type Page } from './pages';
import {
  ClientFault,
  type Request,
  type TraceInput,
} from './protocol';
import {
  NavigationRateLimitObserver,
  type RateLimitResponse,
} from './rate-limit-response';
import { PaceFacts, type SlowDown } from './pace';
import { evaluate } from './browser/evaluate';
import { nativeBoolean, type BrowserCommandFailure, type BrowserCommandRejection } from './browser/facts';
import { Held, type Command } from './browser/held';
import { open } from './browser/open';
import { reload } from './browser/reload';

export type { BrowserCommandFailure } from './browser/facts';

/** The width that a page of Instagram fills with its menu and its photos side by side. */
const FULL_WIDTH = 1010;
/** Its menu at the left, and the width from which a page has it there and not at the bottom. */
const MENU = 72;
const MENU_FROM = 768;
/** Longer than a page may take to open. */
const LEAD_MS = 40_000;

/** One mounted remote view. Only the owned Rust pipe can evaluate browser scripts. */
export class BrowserHost extends Held {
  private place: Page;
  private page!: WebContents;
  private lost = false;
  /** The app quits, so nothing more is opened. */
  private leaving = false;
  private active: Promise<unknown> | null = null;
  private bounds = { x: 0, y: 0, width: 0, height: 0 };
  /** Who the page listens to. A page that is only watched is drawn smaller, so that it fills its place. */
  private handsOn = true;
  /** The owner asked for the page and has it until it is given back. */
  lent = false;
  /** When it was last used then. */
  touched = 0;
  /** When a page was last opened for the owner by itself. */
  private ledAt = -Infinity;
  /** Work has the page until it has ended and stopped what still loads. A page opened for the owner before would be stopped too, and be given up. */
  private working = false;
  private drawable = false;
  private viewport: BrowserViewport = { x: 240, y: 190, width: 1000, height: 720, visible: true };
  private requestsSent = 0;
  private readonly pace: PaceFacts;
  /** How many requests the pages have sent to Instagram since the app opened. Only the number. */
  get pageRequests(): number {
    return this.requestsSent;
  }
  private lastRoom: { width: number; height: number } | undefined;
  constructor(
    private readonly window: BrowserWindow,
    private readonly session: Session,
    readonly changed: (patch: Partial<DesktopState['browser']>) => void,
    private readonly onTrace?: (input: TraceInput) => void,
    private readonly slowedDown: (said?: string) => void = () => {},
    /** Gets the pictures of a page that is not in the window, and nothing when there is none. */
    private readonly picture: (jpeg: Buffer | null) => void = () => {},
    private readonly note: (message: string) => void = () => {},
  ) {
    super();
    this.session.setPermissionRequestHandler((_c, _p, cb) => cb(false));
    this.session.setPermissionCheckHandler(() => false);
    this.session.setDevicePermissionHandler(() => false);
    this.session.setDisplayMediaRequestHandler((_r, cb) => cb(null));
    this.session.on('will-download', (event) => event.preventDefault());
    const pages = {
      urls: LOADED,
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
    this.pace = new PaceFacts(this.session, () => slowedDown());
    this.place = this.create(false);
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
    return this.session.resolveHost(HOST).then(
      ({ endpoints }) => endpoints.length > 0,
      () => false,
    );
  }
  paceFacts(): Promise<string> {
    return this.pace.read(this.pageRequests, this.pageLost);
  }
  /**
   * A page that is gone may be forgotten where it was, also when the window took it along, while
   * the window still tells its changes. It is remembered here, so it can be asked whether it is.
   */
  get contents(): WebContents {
    return (this.page = this.place.contents ?? this.page);
  }
  get quarantined(): boolean {
    return this.unsafe;
  }
  /**
   * Whether a page broke down, or was given up as it answered nothing, since this work began. It
   * stays so after a new one came: the post that was open is left for later because of it.
   */
  get pageLost(): boolean {
    return this.lost || this.unsafe;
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
      this.rateLimitObserver = new NavigationRateLimitObserver(this.contents, this.place.alone, this.slowedDown);
    } catch {
      // An unavailable diagnostic neither stops nor relaunches the browser.
      this.rateLimitObserver = null;
    }
  }
  traceCommand(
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
  /** `alone` for a page to work in, which is drawn whatever becomes of the window. */
  private create(alone: boolean): Page {
    const page = alone
      ? new LonePage(this.window, this.session, this.bounds, this.picture, this.note)
      : new WindowPage(this.window, this.session);
    const c = page.contents!;
    const uses = (event: { preventDefault(): void }): void => {
      if (this.handsOn) this.touched = Date.now();
      else event.preventDefault();
    };
    c.on('before-mouse-event', uses);
    c.on('before-input-event', uses);
    // Never another window. What the owner follows there opens in this one.
    c.setWindowOpenHandler(({ url }) => {
      if (this.lent && this.mayOpen(url)) setImmediate(() => void c.loadURL(url).catch(() => undefined));
      return { action: 'deny' };
    });
    const leads = (event: { isMainFrame: boolean; url: string; preventDefault(): void }): void => {
      if (!event.isMainFrame || this.mayOpen(event.url)) return;
      event.preventDefault();
      // The page stays as it was, so nobody could see where the question is.
      const elsewhere = siteOf(event.url);
      if (c === this.contents && elsewhere) this.changed({ elsewhere });
    };
    c.on('will-frame-navigate', leads);
    c.on('will-redirect', leads);
    c.on('will-attach-webview', (event) => event.preventDefault());
    c.setBackgroundThrottling(false);
    // Until it is ready a page tells nothing that anybody asked for.
    if (page.preparing) void page.preparing.then(() => this.listen(c));
    else this.listen(c);
    return page;
  }
  private listen(c: WebContents): void {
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
      this.fit();
      this.pace.page(url, !this.open, true);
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
      this.changed({ address: publicAddress(url), elsewhere: undefined });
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
      this.lost = true;
      this.forgetResponse();
      this.changed({ loading: false, message: 'Browser interrupted; recovery is preserved' });
    });
  }
  private forgetResponse(): void {
    this.response = null;
    this.managedRateLimitDocument = null;
  }
  beginInvocation(): void {
    if (this.active || this.unsafe) throw new ClientFault('busy');
    this.pendingLoadObservation = null;
    this.working = true;
    this.contents.stop();
    this.open = false;
    this.selectedProfile = null;
    this.generation = 0;
    this.invocation++;
    // What ended before is no loss of this work.
    this.lost = false;
    if (!this.place.alone) this.renew(true);
    this.managedRateLimitDocument = null;
    this.rateLimitObserver?.close();
    this.observeRateLimits();
  }
  async endInvocation(): Promise<void> {
    if (this.active) await this.active.catch(() => undefined);
    this.capturePendingLoadStop();
    this.open = false;
    this.selectedProfile = null;
    this.rateLimitObserver?.close();
    this.rateLimitObserver = null;
    this.managedRateLimitDocument = null;
    if (!this.contents.isDestroyed()) this.contents.stop();
    this.working = false;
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
    // The window comes and goes while its page keeps its size; only a new report of the screen
    // changes that of a page which the owner cannot see at this moment.
    if (
      drawable &&
      (!this.window.isMinimized() ||
        this.bounds.width < 1 ||
        (freshViewport && this.viewport.visible))
    )
      this.bounds = { x: this.viewport.x, y: this.viewport.y, width, height };
    this.drawable = this.viewport.visible && drawable;
    this.fit();
    this.contents.setBackgroundThrottling(false);
  }
  /** Watching must not disturb the work: the page then takes no click, scroll or key. */
  setHandsOn(on: boolean, lent = false): void {
    const lentNow = on && lent && !this.lent;
    this.lent = on && lent;
    // The page before it was lent may have failed at a site that opens only from now on.
    if (lentNow) this.ledAt = -Infinity;
    if (this.handsOn !== on) {
      this.handsOn = on;
      this.fit();
    }
    // Asked for again and again, so work that has not ended yet only puts it off.
    if (on) this.handOver();
    if (this.lent) this.leadHome();
  }
  /** Where nothing was opened yet or it failed, there would be only an empty page to use. */
  private leadHome(): void {
    if (this.working || this.open || this.active || this.unsafe || performance.now() - this.ledAt < LEAD_MS) return;
    if (!forOwner(this.contents.getURL())) this.lead(HOME);
  }
  private mayOpen(address: string): boolean {
    return instagramURL(address) || (this.lent && forOwner(address));
  }
  private lead(address: string): void {
    this.ledAt = performance.now();
    void this.navigate(address).catch(() => undefined);
  }
  /** The owner can use a page only in the window, so the one that asks for something opens there again. */
  private handOver(): void {
    if (this.working || !this.place.alone || this.open || this.active || this.unsafe) return;
    const address = this.contents.isDestroyed() ? '' : this.contents.getURL();
    this.renew(false);
    if (instagramURL(address)) this.lead(address);
  }
  /**
   * The size of the page. While it is only watched, it is as wide as the photos beside its menu
   * need, and the owner sees a smaller picture of it, without the menu and the bar for scrolling.
   * The page itself is never zoomed: it would tell Instagram of a less sharp screen, and get
   * smaller photos.
   */
  private fit(): void {
    const c = this.contents;
    if (c.isDestroyed()) return;
    const { width } = this.bounds;
    const whole = this.handsOn || width < 1;
    const watched = this.place.alone && !whole;
    const scale = watched ? Math.min(1, Math.max(0.4, width / (FULL_WIDTH - MENU))) : 1;
    this.place.place(this.bounds, this.drawable, {
      left: watched && width / scale + MENU >= MENU_FROM ? MENU : 0,
      bar: watched,
      scale,
    });
    // Earlier versions zoomed it, and Chromium remembers that for the address.
    if (Math.abs(c.getZoomFactor() - 1) > 0.01) c.setZoomFactor(1);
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
      this.lost = true;
      if ((await gone) || c.isDestroyed()) this.unsafe = false;
    } catch {
      /* Keep manual work quarantined until process exit. */
    }
  }
  async bounded<T>(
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
  /** A new page in the place of the old one, which is gone afterwards. */
  private renew(alone = this.place.alone): void {
    this.forgetResponse();
    this.pendingLoadObservation = null;
    this.rateLimitObserver?.close();
    this.rateLimitObserver = null;
    this.place.end();
    this.picture(null);
    this.place = this.create(alone);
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
  /** Nothing was opened in this page yet, so no script can read anything there. */
  private blank(): boolean {
    const c = this.contents;
    if (c.isDestroyed() || !isBlank(c.getURL()) || c.isCrashed()) return false;
    return this.place.preparing !== undefined || !c.isLoadingMainFrame();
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
      return this.blank() ? 'blank' : 'ready';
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
    if (this.place.preparing) {
      await this.bounded(this.place.preparing, r.timeout, signal, false);
      if (r.generation !== this.generation || !this.open) throw new ClientFault('stale_session');
    }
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
    const command: Command = { r, signal, onFailure, c, epoch, invocation, requestId, generation, failure };
    if (op === 'evaluate') return evaluate(this, command);
    if (op === 'navigate') return open(this, command);
    if (op === 'reload') return reload(this, command);
    throw new ClientFault('protocol');
  }
  async navigate(address: string): Promise<void> {
    if (this.open || this.active || this.unsafe) throw new ClientFault('busy');
    const url = addressURL(address);
    // What the owner opens is for the owner to use.
    if (this.place.alone) this.renew(false);
    this.changed({ loading: true, address: publicAddress(url), message: 'Opening Instagram' });
    await this.bounded(this.contents.loadURL(url), 35, new AbortController().signal, true);
  }
  async switchInstagramAccount(): Promise<void> {
    if (this.open || this.active || this.unsafe) throw new ClientFault('busy');
    // Close the old page before removing cookies it could otherwise recreate.
    this.renew(false);
    this.changed({
      address: SIGN_IN,
      canGoBack: false,
      loading: true,
      visibility: 'unknown',
      message: 'Signing out of Instagram in MuseLens',
    });
    const task = (async () => {
      try {
        await this.session.clearData({
          origins: [ORIGIN],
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
      if (this.leaving) return;
      await this.bounded(this.contents.loadURL(SIGN_IN), 35, new AbortController().signal, true);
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
  /** The app quits. A page that still opens is given up, and a sign-out is finished. */
  leave(): void {
    this.leaving = true;
    if (!this.contents.isDestroyed()) this.contents.stop();
  }
  dispose(): void {
    this.rateLimitObserver?.close();
    this.rateLimitObserver = null;
    this.managedRateLimitDocument = null;
    this.place.end();
  }
}
