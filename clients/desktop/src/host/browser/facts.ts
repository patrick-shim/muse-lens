/** What is known of a command to a page that did not end well. */
import type { WebContents, WebFrameMain } from 'electron';
import { sameRoute } from './addresses';
import { isBlank } from './pages';
import { ClientFault, type Request } from '../base/protocol';
import type { NavigationNetworkObservation } from '../instagram/rate-limit-response';

export function normalized(value: unknown): string {
  if (value === null || value === undefined) return '';
  const result = typeof value === 'string' ? value : JSON.stringify(value);
  if (result === undefined || Buffer.byteLength(result) >= 1_048_000)
    throw new ClientFault('protocol');
  return result;
}
export interface BrowserCommandFacts {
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
export type BrowserCommandRejection = BrowserCommandFacts & {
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

export function nativeBoolean(read: () => boolean): boolean | null {
  try {
    const value = read();
    return typeof value === 'boolean' ? value : null;
  } catch {
    return null;
  }
}
export function liveFrame(frame: WebFrameMain): boolean {
  return (
    nativeBoolean(() => frame.isDestroyed()) === false &&
    nativeBoolean(() => frame.detached) === false
  );
}

/** Whether the page is at the wanted address. What it does not tell stays unknown. */
export function pageAddress(c: WebContents, wanted: string) {
  const facts = { urlEmpty: null as boolean | null, requestedRouteMatch: null as boolean | null };
  try {
    const observed = c.getURL();
    facts.urlEmpty = isBlank(observed);
    facts.requestedRouteMatch = sameRoute(observed, wanted);
  } catch {
    /* Unavailable public native facts stay unknown. */
  }
  return facts;
}
/** The same of its main frame, which may have gone by itself. */
export function frameState(c: WebContents, wanted: string) {
  const facts = {
    frameDestroyed: null as boolean | null,
    frameDetached: null as boolean | null,
    frameLive: null as boolean | null,
    frameUrlEmpty: null as boolean | null,
    frameRequestedRouteMatch: null as boolean | null,
  };
  try {
    const frame = c.mainFrame;
    facts.frameDestroyed = nativeBoolean(() => frame.isDestroyed());
    facts.frameDetached = nativeBoolean(() => frame.detached);
    if (facts.frameDestroyed !== null && facts.frameDetached !== null)
      facts.frameLive = !facts.frameDestroyed && !facts.frameDetached;
    const observed = frame.url;
    facts.frameUrlEmpty = isBlank(observed);
    facts.frameRequestedRouteMatch = sameRoute(observed, wanted);
  } catch {
    /* The frame may have detached independently. */
  }
  return facts;
}

export function nativeLoadError(error: unknown): number | null {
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
