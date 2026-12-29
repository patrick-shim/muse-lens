import type { WebContents } from 'electron';
import { RefusalWords } from './refusal';

export type RateLimitResponse = {
  source: 'network' | 'cache' | 'service_worker' | 'unknown';
  retryAfterAt?: number;
};

/** Event observations only; absence is unknown until observation was ready at watch. */
export type NavigationNetworkObservation = {
  enableReady: boolean;
  enableReadyAtWatch: boolean;
  ambiguous: boolean;
  requestObserved: boolean | null;
  responseObserved: boolean | null;
  extraInfoObserved: boolean | null;
  frameCommitObserved: boolean | null;
  loadingFailedObserved: boolean | null;
};

type DocumentRequest = { id: string; frame: string; loader: string };
type Observation = {
  url: string;
  enableReadyAtWatch: boolean;
  request?: DocumentRequest;
  commit?: { frame: string; loader: string };
  delivered?: 'cache' | 'service_worker' | 'unknown';
  extraExpected?: boolean;
  wire?: { status: number; retryAfterAt?: number };
  cached?: boolean;
  status?: number;
  ambiguous?: boolean;
  loadingFailed?: boolean;
};

function fields(value: unknown): Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}

export function retryAfterTime(headers: unknown, receivedAt: number): number | undefined {
  const values = Object.entries(fields(headers)).filter(([key]) => key.toLowerCase() === 'retry-after');
  const raw = values.length === 1 ? values[0]?.[1] : null;
  if (typeof raw !== 'string' || /[\r\n]/.test(raw)) return;
  const value = raw.replace(/^[\t ]+|[\t ]+$/g, '');
  if (value.length > 64) return;
  if (/^\d+$/.test(value)) {
    const at = receivedAt + Number(value) * 1000;
    return Number.isSafeInteger(at) && at <= 8_640_000_000_000_000 ? at : undefined;
  }
  const at = Date.parse(value);
  return Number.isFinite(at) && new Date(at).toUTCString() === value ? at : undefined;
}

/** Read-only observation of the document request that the host already owns. */
export class NavigationRateLimitObserver {
  private watching: Observation | null = null;
  private owned = false;
  private enableReady = false;
  private readonly debugger: WebContents['debugger'];
  private readonly words: RefusalWords;

  /** `shared` when the page keeps its line for itself, which then stays. */
  constructor(
    private readonly contents: WebContents,
    private readonly shared = false,
    said: (words: string) => void = () => {},
  ) {
    this.debugger = contents.debugger;
    this.words = new RefusalWords(this.debugger, said);
    if (this.debugger.isAttached()) {
      if (!shared) return;
    } else this.debugger.attach('1.3');
    this.owned = true;
    this.debugger.on('detach', this.detached);
    this.debugger.on('message', this.message);
    // On a blank target CDP might only respond after navigation starts.
    // Evidence is optional and never delays, redirects or repeats the request.
    void Promise.all([
      this.debugger.sendCommand('Page.enable'),
      this.debugger.sendCommand('Network.enable'),
    ]).then(() => {
      if (this.owned) this.enableReady = true;
    }).catch(() => this.close());
  }

  watch(url: string): void {
    this.watching = this.owned ? { url, enableReadyAtWatch: this.enableReady } : null;
  }

  /** False means no matching event recorded, never proof a request was not sent. */
  pending(url: string): NavigationNetworkObservation | null {
    try {
      const observed = this.watching;
      if (
        !this.owned || !observed || observed.url !== url ||
        this.contents.isDestroyed() || !this.debugger.isAttached()
      ) return null;
      const ambiguous = observed.ambiguous === true;
      const complete = this.enableReady && observed.enableReadyAtWatch && !ambiguous;
      const observation = (positive: boolean): boolean | null =>
        positive ? true : complete ? false : null;
      return {
        enableReady: this.enableReady,
        enableReadyAtWatch: observed.enableReadyAtWatch,
        ambiguous,
        requestObserved: ambiguous ? null : observation(observed.request !== undefined),
        responseObserved: ambiguous ? null : observation(observed.delivered !== undefined),
        extraInfoObserved: ambiguous ? null : observation(observed.wire !== undefined),
        frameCommitObserved: ambiguous ? null : observation(observed.commit !== undefined),
        // This event was matched to the exact request before ambiguity was set.
        loadingFailedObserved: observation(observed.loadingFailed === true),
      };
    } catch {
      return null;
    }
  }

  async captureCommittedFrame(url: string): Promise<void> {
    const observed = this.watching;
    if (!observed || observed.url !== url || observed.ambiguous || observed.commit || !observed.request)
      return;
    try {
      // A cross-process first navigation can commit before Page emits a frame
      // event on the new renderer. Read its current root without delaying ACK.
      const tree = fields(await this.debugger.sendCommand('Page.getFrameTree'));
      if (this.watching !== observed || observed.ambiguous) return;
      this.noteCommittedFrame(observed, fields(fields(tree.frameTree).frame));
    } catch {
      /* Missing diagnostic evidence leaves provenance unknown. */
    }
  }

  response(url: string, status = 429): RateLimitResponse {
    const observed = this.watching;
    if (
      !observed ||
      observed.ambiguous ||
      observed.url !== url ||
      !observed.request ||
      !observed.commit ||
      observed.request.frame !== observed.commit.frame ||
      observed.request.loader !== observed.commit.loader ||
      observed.status !== status ||
      observed.delivered === undefined
    )
      return { source: 'unknown' };
    if (observed.delivered === 'service_worker') return { source: 'service_worker' };
    if (observed.delivered === 'cache' || observed.cached) return { source: 'cache' };
    if (!observed.extraExpected || observed.wire?.status !== status) return { source: 'unknown' };
    const retryAfterAt = observed.wire.retryAfterAt;
    return retryAfterAt === undefined ? { source: 'network' } : { source: 'network', retryAfterAt };
  }

  close(): void {
    if (!this.owned) return;
    this.detached();
    try {
      if (!this.debugger.isAttached()) return;
      if (!this.shared) return this.debugger.detach();
      for (const part of ['Network', 'Page'])
        void this.debugger.sendCommand(`${part}.disable`).catch(() => undefined);
    } catch {
      /* The browser may already have torn down the target. */
    }
  }

  private readonly detached = (): void => {
    this.owned = false;
    this.enableReady = false;
    this.watching = null;
    this.debugger.removeListener('detach', this.detached);
    this.debugger.removeListener('message', this.message);
  };

  private noteCommittedFrame(observed: Observation, frame: Record<string, unknown>): void {
    const request = observed.request;
    if (
      !request ||
      frame.parentId !== undefined ||
      frame.url !== observed.url ||
      frame.id !== request.frame ||
      frame.loaderId !== request.loader
    ) {
      observed.ambiguous = true;
      return;
    }
    observed.commit = { frame: request.frame, loader: request.loader };
  }

  private readonly message = (
    _event: unknown,
    method: string,
    parameters: unknown,
    sessionId?: string,
  ): void => {
    if (!sessionId) this.words.heard(method, parameters);
    const observed = this.watching;
    if (!observed || observed.ambiguous || sessionId) return;
    const params = fields(parameters);
    const request = observed.request;
    if (method === 'Network.requestWillBeSent') {
      if (request && params.requestId === request.id) {
        // CDP reuses its id across redirect hops. Never mix their ExtraInfo.
        observed.ambiguous = true;
        return;
      }
      const outgoing = fields(params.request);
      if (params.type !== 'Document' || outgoing.url !== observed.url) return;
      if (
        request ||
        params.redirectResponse !== undefined ||
        typeof params.requestId !== 'string' ||
        typeof params.frameId !== 'string' ||
        typeof params.loaderId !== 'string' ||
        !params.loaderId ||
        outgoing.method !== 'GET'
      ) {
        observed.ambiguous = true;
        return;
      }
      observed.request = { id: params.requestId, frame: params.frameId, loader: params.loaderId };
      return;
    }
    if (method === 'Page.frameNavigated') {
      const frame = fields(params.frame);
      if (frame.parentId !== undefined) return;
      if (params.type === 'BackForwardCacheRestore') observed.ambiguous = true;
      else this.noteCommittedFrame(observed, frame);
      return;
    }
    if (!request || params.requestId !== request.id) return;
    if (method === 'Network.requestServedFromCache') observed.cached = true;
    if (method === 'Network.responseReceivedExtraInfo') {
      if (observed.wire || typeof params.statusCode !== 'number') {
        observed.ambiguous = true;
        return;
      }
      const status = params.statusCode;
      const retryAfterAt = status === 429 ? retryAfterTime(params.headers, Date.now()) : undefined;
      observed.wire = retryAfterAt === undefined ? { status } : { status, retryAfterAt };
    }
    if (method === 'Network.responseReceived') {
      const response = fields(params.response);
      if (
        observed.delivered !== undefined ||
        params.type !== 'Document' ||
        params.loaderId !== request.loader ||
        (params.frameId !== undefined && params.frameId !== request.frame) ||
        response.url !== observed.url ||
        !Number.isInteger(response.status) || Number(response.status) < 100 || Number(response.status) > 599
      ) {
        observed.ambiguous = true;
        return;
      }
      observed.delivered = response.fromServiceWorker === true
        ? 'service_worker'
        : response.fromDiskCache === true || response.fromPrefetchCache === true
          ? 'cache'
          : 'unknown';
      observed.status = Number(response.status);
      observed.extraExpected =
        params.hasExtraInfo === true &&
        response.securityState === 'secure' &&
        typeof fields(response.securityDetails).protocol === 'string';
    }
    if (method === 'Network.loadingFailed') {
      observed.loadingFailed = true;
      observed.ambiguous = true;
    }
  };
}
