/** What a page tells of itself while it opens, is used and ends. */
import type { WebContents } from 'electron';
import type { PaceFacts } from '../instagram/pace';
import { publicAddress } from './addresses';
import type { Drawn } from './drawn';
import type { Held } from './held';

export interface Listening extends Held {
  readonly pace: PaceFacts;
  readonly drawn: Drawn;
  /** The last answer of the server says nothing about the page any more. */
  forgetResponse(): void;
  /** The program of the page ended by itself. */
  pageDied(): void;
}

export function listen(on: Listening, c: WebContents): void {
  c.on('did-start-navigation', (details) => {
    if (c === on.contents && details.isMainFrame && !details.isSameDocument)
      on.forgetResponse();
  });
  c.on('did-finish-load', () => {
    if (c.isDestroyed() || c !== on.contents) return;
    c.setBackgroundThrottling(false);
    on.changed({
      loading: false,
      address: publicAddress(c.getURL()),
      canGoBack: c.navigationHistory.canGoBack(),
      message:
        on.response?.status === 429
          ? 'Instagram page reported HTTP 429'
          : 'Instagram is ready',
    });
    const epoch = on.document;
    void c
      .executeJavaScript('document.visibilityState', false)
      .then((value) => {
        if (
          !c.isDestroyed() &&
          c === on.contents &&
          epoch === on.document &&
          (value === 'hidden' || value === 'visible')
        )
          on.changed({ visibility: value });
      })
      .catch(() => undefined);
  });
  c.on('did-start-loading', () => on.changed({ loading: true, message: 'Loading Instagram' }));
  c.on('did-stop-loading', () => {
    if (!c.isDestroyed())
      on.changed({ loading: false, canGoBack: c.navigationHistory.canGoBack() });
  });
  c.on('did-navigate', (_event, url, httpResponseCode) => {
    if (c !== on.contents) return;
    on.drawn.fit();
    on.pace.page(url, !on.open, true);
    on.document++;
    on.response =
      Number.isInteger(httpResponseCode) && httpResponseCode >= 100 && httpResponseCode <= 599
        ? {
            contents: c,
            document: on.document,
            invocation: on.invocation,
            generation: on.generation,
            url,
            status: httpResponseCode,
          }
        : null;
    on.changed({ address: publicAddress(url), elsewhere: undefined });
  });
  c.on('did-navigate-in-page', (_event, url, main) => {
    if (main && c === on.contents) {
      on.managedRateLimitDocument = null;
      on.pace.page(url, !on.open);
      on.changed({ address: publicAddress(url) });
    }
  });
  c.on('input-event', (_event, input) => {
    if (c === on.contents && ['mouseWheel', 'gestureScrollBegin'].includes(input.type))
      on.pace.scrolled(c.getURL());
  });
  c.on('render-process-gone', () => {
    if (c !== on.contents) return;
    on.pageDied();
    on.changed({ loading: false, message: 'Browser interrupted; recovery is preserved' });
  });
}
