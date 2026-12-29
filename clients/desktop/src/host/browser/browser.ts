import type { BrowserWindow, Session, WebContents } from 'electron';
import type { BrowserViewport, DesktopState } from '../base/contracts';
import { ClientFault, type Request, type TraceInput } from '../base/protocol';
import { forOwner, HOME, HOST, SIGN_IN, siteOf } from '../instagram/instagram';
import { PaceFacts, type SlowDown } from '../instagram/pace';
import { NavigationRateLimitObserver, type RateLimitResponse } from '../instagram/rate-limit-response';
import { addressURL, instagramURL, publicAddress } from './addresses';
import { bounded, tells } from './bounded';
import { commandOf, traceOf } from './command';
import { Drawn } from './drawn';
import { evaluate } from './evaluate';
import type { BrowserCommandFailure } from './facts';
import { Held } from './held';
import { listen } from './listening';
import { open } from './open';
import { isBlank, LonePage, WindowPage, type Page } from './pages';
import { reload } from './reload';
import { counts, refuseAll, signOut } from './session';

export type { BrowserCommandFailure } from './facts';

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
  readonly drawn: Drawn;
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
  private requestsSent = 0;
  readonly pace: PaceFacts;
  /** How many requests the pages have sent to Instagram since the app opened. Only the number. */
  get pageRequests(): number {
    return this.requestsSent;
  }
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
    refuseAll(session);
    counts(session, {
      sent: () => this.requestsSent++,
      answered: (details) => this.pace.answered(details),
      unanswered: (details) => this.pace.unanswered(details),
    });
    this.drawn = new Drawn(window, () => ({ contents: this.contents, page: this.place, handsOn: this.handsOn }));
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
      this.onTrace(traceOf(this, request, event, level, facts, duration));
    } catch {
      /* Diagnostics never change browser ownership or outcome. */
    }
  }
  /** `alone` for a page to work in, which is drawn whatever becomes of the window. */
  private create(alone: boolean): Page {
    const page = alone
      ? new LonePage(this.window, this.session, this.drawn.bounds, this.picture, this.note)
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
    if (page.preparing) void page.preparing.then(() => listen(this, c));
    else listen(this, c);
    return page;
  }
  forgetResponse(): void {
    this.response = null;
    this.managedRateLimitDocument = null;
  }
  pageDied(): void {
    this.document++;
    this.lost = true;
    this.forgetResponse();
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
  setViewport(value: BrowserViewport): boolean {
    return this.drawn.setViewport(value);
  }
  layout(): void {
    this.drawn.layout();
  }
  /** Watching must not disturb the work: the page then takes no click, scroll or key. */
  setHandsOn(on: boolean, lent = false): void {
    const lentNow = on && lent && !this.lent;
    this.lent = on && lent;
    // The page before it was lent may have failed at a site that opens only from now on.
    if (lentNow) this.ledAt = -Infinity;
    if (this.handsOn !== on) {
      this.handsOn = on;
      this.drawn.fit();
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
    try {
      // Before its first page a view has no program, and ending none tells nothing.
      const gone = c.getOSProcessId() === 0 ? false : tells(c, 'render-process-gone', 2500);
      c.forcefullyCrashRenderer();
      if (await gone) this.unsafe = false;
    } catch {
      /* It is given up below. */
    }
    if (!this.unsafe || this.window.isDestroyed()) return;
    try {
      // Electron ends a closed page a moment later.
      const gone = tells(c, 'destroyed', 2500);
      this.renew();
      this.lost = true;
      if ((await gone) || c.isDestroyed()) this.unsafe = false;
    } catch {
      /* Keep manual work quarantined until process exit. */
    }
  }
  bounded<T>(
    promise: Promise<T>,
    seconds: number,
    signal: AbortSignal,
    mutation: boolean,
    rejected?: (error: unknown) => void,
    beforeInterrupt?: () => void,
  ): Promise<T> {
    return bounded(promise, seconds, signal, {
      rejected,
      beforeInterrupt,
      ...(mutation ? { uncertain: () => this.uncertain() } : {}),
    });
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
    const command = commandOf(this, r, signal, onFailure);
    const { op } = r;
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
        await signOut(this.session);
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
