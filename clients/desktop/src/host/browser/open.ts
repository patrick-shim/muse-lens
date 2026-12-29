/** Opening an address, until its own document is there. */
import { canonicalRoute, instagramURL, sameRoute } from './addresses';
import { isPost } from '../instagram/instagram';
import { ClientFault } from '../base/protocol';
import type { NavigationNetworkObservation } from '../instagram/rate-limit-response';
import { frameState, nativeBoolean, nativeLoadError, pageAddress } from './facts';
import type { Command, Held } from './held';

const UNKNOWN_ADDRESS = { urlEmpty: null, requestedRouteMatch: null };
const UNKNOWN_FRAME = {
  frameDestroyed: null,
  frameDetached: null,
  frameLive: null,
  frameUrlEmpty: null,
  frameRequestedRouteMatch: null,
};

function kindOf(route: string | null): 'profile' | 'post' | 'other' {
  if (route === null) return 'other';
  return isPost(route) ? 'post' : 'profile';
}

/**
 * What the page did since it was asked for the address.
 * A retained page remains executable until the new main document commits.
 * Readiness may run before subresources finish, but never on that old page.
 */
class Opening {
  readonly observation = Symbol();
  readonly url: string;
  started = false;
  conflictingStart = false;
  commitObserved = false;
  loadSettled = false;
  committed: number | null = null;
  committedRoute: string | null = null;
  readonly freshDocument: Promise<void>;
  rejectCommit!: (error: unknown) => void;
  private complete!: () => void;
  private interruptionCaptured = false;

  constructor(
    private readonly on: Held,
    private readonly command: Command,
  ) {
    this.url = String(command.r.args['url']);
    this.freshDocument = new Promise<void>((resolve, reject) => {
      this.complete = resolve;
      this.rejectCommit = reject;
    });
  }

  /** Whether the page still is at this command. */
  current(): boolean {
    const { on, command } = this;
    return (
      command.c === on.contents &&
      on.open &&
      command.generation === on.generation &&
      command.invocation === on.invocation &&
      on.loadObservation === this.observation
    );
  }

  /** Whether the document that came is still the one of the page. */
  admitted(): boolean {
    const { c } = this.command;
    return (
      this.current() &&
      this.started &&
      !this.conflictingStart &&
      this.committed !== null &&
      this.on.document === this.committed &&
      !c.isDestroyed() &&
      c.getURL() === this.committedRoute
    );
  }

  readonly start = (details: {
    isMainFrame: boolean;
    isSameDocument: boolean;
    url: string;
  }): void => {
    if (!details.isMainFrame || details.isSameDocument || !this.current()) return;
    if (this.started || details.url !== this.url) this.conflictingStart = true;
    else this.started = true;
  };

  readonly commit = (_event: unknown, observed: string): void => {
    const { on } = this;
    const { c, epoch } = this.command;
    if (this.current()) this.commitObserved = true;
    if (
      !this.current() ||
      !this.started ||
      this.conflictingStart ||
      on.document <= epoch ||
      c.isDestroyed() ||
      !instagramURL(observed) ||
      c.getURL() !== observed
    )
      return;
    // Fresh redirects remain readable for the native login/restriction probe.
    // Only native readiness/ownership can admit the requested profile/media.
    this.committed = on.document;
    this.committedRoute = observed;
    this.complete();
  };

  private facts() {
    const { c, epoch, requestId, generation, invocation } = this.command;
    const contentsDestroyed = c.isDestroyed();
    return {
      op: 'navigate' as const,
      requestId,
      generation,
      invocation,
      document: epoch,
      documentChanged: epoch !== this.on.document,
      contentsDestroyed,
      loading: contentsDestroyed ? null : nativeBoolean(() => c.isLoadingMainFrame()),
      nativeError: null,
      ...(contentsDestroyed ? UNKNOWN_ADDRESS : pageAddress(c, this.url)),
    };
  }

  /**
   * Takes native predicates before the timeout fuse changes the document or frame.
   * No DOM execution, extra request, raw URL, response body or exception is observed.
   */
  readonly incomplete = (): void => {
    const { onFailure, c, generation, invocation } = this.command;
    if (this.interruptionCaptured || !onFailure || !this.current()) return;
    this.interruptionCaptured = true;
    try {
      const facts = this.facts();
      const response = this.on.response;
      const httpStatus =
        response?.contents === c &&
        response.document === this.on.document &&
        response.invocation === invocation &&
        response.generation === generation
          ? response.status
          : null;
      onFailure({
        reason: 'navigation_incomplete',
        ...facts,
        ...(facts.contentsDestroyed ? UNKNOWN_FRAME : frameState(c, this.url)),
        navigationStarted: this.started,
        conflictingStart: this.conflictingStart,
        commitObserved: this.commitObserved,
        commitAdmitted: this.committed !== null,
        loadSettled: this.loadSettled,
        httpStatus,
        requestedRouteKind: kindOf(canonicalRoute(this.url, false)),
        network: this.pendingNetwork(),
      });
    } catch {
      /* Observation cannot replace the interruption or its fuse. */
    }
  };

  private pendingNetwork(): NavigationNetworkObservation | null {
    try {
      return this.on.rateLimitObserver?.pending(this.url) ?? null;
    } catch {
      /* An optional observer cannot hide the existing native failure facts. */
      return null;
    }
  }

  /** The owner stops while the page still loads. */
  readonly pending = (): void => {
    const { onFailure, signal } = this.command;
    if (!onFailure || signal.aborted || !this.current()) return;
    try {
      onFailure({
        reason: 'load_pending_at_stop',
        ...this.facts(),
        frameDestroyed: null,
        frameDetached: null,
        pending: true,
      });
    } catch {
      /* Observation cannot change settlement or native stop. */
    }
  };

  /** Instagram sends the page on to another site, which the page never opens. */
  readonly sentAway = (event: { isMainFrame: boolean; url: string }): void => {
    if (event.isMainFrame && this.current() && !instagramURL(event.url))
      this.rejectCommit(new ClientFault('other_site'));
  };

  /** Goes on beside the fresh document, which may be there long before everything is loaded. */
  load(): void {
    const { on } = this;
    const { r, c, invocation, failure } = this.command;
    const load = c.loadURL(this.url);
    on.pendingLoadObservation = this.pending;
    const settled = (): void => {
      this.loadSettled = true;
      if (on.pendingLoadObservation === this.pending) on.pendingLoadObservation = null;
    };
    void load.then(settled, (error: unknown) => {
      settled();
      this.rejectCommit(error);
      if (
        c === on.contents &&
        on.open &&
        r.generation === on.generation &&
        invocation === on.invocation
      ) {
        if (on.loadObservation === this.observation)
          failure('load_rejected', null, nativeLoadError(error));
        on.changed({
          loading: false,
          message: 'Page navigation did not finish; check Instagram',
        });
      }
    });
  }
}

export async function open(on: Held, command: Command): Promise<string> {
  const { r, signal, c } = command;
  const opening = new Opening(on, command);
  const { url } = opening;
  on.loadObservation = opening.observation;
  on.rateLimitObserver?.watch(url);
  c.on('did-start-navigation', opening.start);
  c.on('did-navigate', opening.commit);
  c.on('will-redirect', opening.sentAway);
  try {
    opening.load();
    await on.bounded(opening.freshDocument, r.timeout, signal, true, undefined, opening.incomplete);
    if (!opening.admitted()) throw new ClientFault('stale_session');
    if (on.response?.status === 429) {
      on.managedRateLimitDocument = opening.committed;
      void on.rateLimitObserver?.captureCommittedFrame(on.response.url);
    }
    const route = opening.committedRoute;
    if (canonicalRoute(url, false) === url && isPost(url) && route !== url) {
      // Leave the committed redirect available for native login or
      // restriction classification without acknowledging it as this post.
      on.traceCommand(r, 'refuse', 'warning', {
        reason: 'wrong_route',
        acknowledged: false,
        document_changed: true,
      });
      throw new ClientFault('post_route_refused');
    }
    on.traceCommand(r, 'decision', 'info', {
      reason: 'fresh_document',
      acknowledged: true,
      document_changed: true,
      route_matches: route !== null && sameRoute(route, url),
      complete: !c.isLoadingMainFrame(),
    });
    return 'started';
  } finally {
    c.removeListener('did-start-navigation', opening.start);
    c.removeListener('did-navigate', opening.commit);
    c.removeListener('will-redirect', opening.sentAway);
  }
}
