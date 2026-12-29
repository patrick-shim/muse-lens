/** Loading the page that is open once more, from Instagram and not from what the page remembers. */
import { canonicalRoute, sameRoute } from './addresses';
import { isPost } from '../instagram/instagram';
import { ClientFault } from '../base/protocol';
import { liveFrame, nativeLoadError } from './facts';
import type { Command, Held } from './held';

export async function reload(on: Held, command: Command): Promise<string> {
  const { r, signal, c, epoch, invocation, generation, failure } = command;
  const url = String(r.args['url']);
  const observed = c.getURL();
  if (!sameRoute(observed, url)) throw new ClientFault('navigation_failed');
  const frame = c.mainFrame;
  if (!liveFrame(frame)) {
    failure('execution_rejected', frame);
    throw new ClientFault('navigation_failed');
  }
  const observation = Symbol();
  on.loadObservation = observation;
  on.pendingLoadObservation = null;
  on.rateLimitObserver?.watch(url);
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
    if (started && on.document > epoch) complete();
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
      isPost(url)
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
    await on.bounded(Promise.all([dispatch(), loaded]), r.timeout, signal, true, (error) => {
      if (on.loadObservation === observation)
        failure('load_rejected', null, nativeLoadError(error));
    });
    if (
      c !== on.contents ||
      !on.open ||
      generation !== on.generation ||
      invocation !== on.invocation ||
      on.document <= epoch ||
      !sameRoute(c.getURL(), url)
    )
      throw new ClientFault('navigation_failed');
    if (on.response?.status === 429) {
      on.managedRateLimitDocument = on.document;
      void on.rateLimitObserver?.captureCommittedFrame(on.response.url);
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
