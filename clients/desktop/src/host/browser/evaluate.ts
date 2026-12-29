/** Running a script of the engine in the page, or not at all when the page is another one. */
import type { WebFrameMain } from 'electron';
import { profileAddress } from '../instagram/instagram';
import { isBlank } from './pages';
import { ClientFault, integer, ownershipDocument } from '../base/protocol';
import { liveFrame, normalized } from './facts';
import type { Command, Held } from './held';

export async function evaluate(on: Held, command: Command): Promise<string> {
  const { r, signal, c, epoch, invocation, generation, failure } = command;
        const script = String(r.args['script']);
        const expires = Date.now() + Math.floor(r.timeout * 1000);
        const binding = Object.hasOwn(r.args, 'ownership_document')
          ? ownershipDocument(r.args['ownership_document'])
          : null;
        const unavailable = 'ownership_document_unavailable';
        const response = on.response;
        if (binding?.entry === 'membership_check')
          await on.bounded(
            on.rateLimitObserver?.captureCommittedFrame(binding.url) ?? Promise.resolve(),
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
              on.open &&
              !on.unsafe &&
              on.contents === c &&
              !c.isDestroyed() &&
              on.generation === generation &&
              on.invocation === invocation &&
              on.document === epoch &&
              on.selectedProfile === binding.profile &&
              on.response === response &&
              response?.contents === c &&
              response.document === epoch &&
              response.invocation === invocation &&
              response.generation === generation &&
              (response.status === 200 ||
                (binding.entry === 'membership_check' && [404, 410].includes(response.status))) &&
              (binding.entry !== 'membership_check' ||
                on.rateLimitObserver?.response(binding.url, response.status).source ===
                  'network') &&
              (response.url === binding.url ||
                (binding.entry === 'profile_link' &&
                  response.url === profileAddress(binding.profile))) &&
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
          if (isBlank(c.getURL()) && isBlank(frame.url) && !c.isLoadingMainFrame())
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
          const result = await on.bounded(evaluation, r.timeout, signal, true, () =>
            failure('execution_rejected', frame),
          );
          if (c !== on.contents) throw new ClientFault('stale_session');
          if (!current()) return unavailable;
          return normalized(result);
        } finally {
          if (binding) {
            c.removeListener('did-start-navigation', starting);
            c.removeListener('did-navigate-in-page', moved);
          }
        }
}
