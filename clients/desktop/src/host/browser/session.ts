/** What the session of the page may do, and the requests that its pages send. */
import type { OnCompletedListenerDetails, OnErrorOccurredListenerDetails, Session } from 'electron';
import { ORIGIN, LOADED } from '../instagram/instagram';

/** A page of Instagram gets nothing of this computer, and saves no file by itself. */
export function refuseAll(session: Session): void {
  session.setPermissionRequestHandler((_c, _p, cb) => cb(false));
  session.setPermissionCheckHandler(() => false);
  session.setDevicePermissionHandler(() => false);
  session.setDisplayMediaRequestHandler((_r, cb) => cb(null));
  session.on('will-download', (event) => event.preventDefault());
}

export interface Requests {
  sent(): void;
  answered(details: OnCompletedListenerDetails): void;
  unanswered(details: OnErrorOccurredListenerDetails): void;
}

/** Counted when each one ends, because only then is it known whether the cache answered it. */
export function counts(session: Session, requests: Requests): void {
  const pages = { urls: LOADED };
  session.webRequest?.onBeforeRedirect(pages, ({ fromCache }) => {
    if (!fromCache) requests.sent();
  });
  // Electron keeps one listener for each of these events.
  session.webRequest?.onCompleted(pages, (details) => {
    if (details.fromCache) return;
    requests.answered(details);
    requests.sent();
  });
  session.webRequest?.onErrorOccurred(pages, (details) => {
    if (details.error === 'net::ERR_BLOCKED_BY_CLIENT') return;
    requests.unanswered(details);
    requests.sent();
  });
}

/** Takes the login of Instagram out of the session. */
export async function signOut(session: Session): Promise<void> {
  await session.clearData({
    origins: [ORIGIN],
    dataTypes: ['cookies'],
    originMatchingMode: 'origin-in-all-contexts',
  });
  await session.cookies.flushStore();
}
