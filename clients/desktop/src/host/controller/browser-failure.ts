/** What is kept and told of a command that the browser could not finish. */
import type { BrowserCommandFailure } from '../browser/browser';

/**
 * Only what the checks saw before the end, never the input or the error. A later refusal to
 * load must not take the place of this richer one.
 */
export function failureSnapshot(
  facts: Extract<BrowserCommandFailure, { reason: 'navigation_incomplete' }>,
): Record<string, unknown> {
  const flag = (value: unknown): boolean | null => (typeof value === 'boolean' ? value : null);
  const number = (
    value: unknown,
    minimum = 0,
    maximum = Number.MAX_SAFE_INTEGER,
  ): number | null =>
    typeof value === 'number' &&
    Number.isSafeInteger(value) &&
    value >= minimum &&
    value <= maximum
      ? value
      : null;
  const network = facts.network;
  return {
    format: 1,
    capturedAt: new Date().toISOString(),
    reason: 'navigation_incomplete',
    op: 'navigate',
    requestId: number(facts.requestId, 1),
    generation: number(facts.generation),
    invocation: number(facts.invocation),
    document: number(facts.document),
    documentChanged: flag(facts.documentChanged),
    contentsDestroyed: flag(facts.contentsDestroyed),
    frameDestroyed: flag(facts.frameDestroyed),
    frameDetached: flag(facts.frameDetached),
    loading: flag(facts.loading),
    nativeError: number(facts.nativeError, -2_147_483_648, 2_147_483_647),
    navigationStarted: flag(facts.navigationStarted),
    conflictingStart: flag(facts.conflictingStart),
    commitObserved: flag(facts.commitObserved),
    commitAdmitted: flag(facts.commitAdmitted),
    loadSettled: flag(facts.loadSettled),
    urlEmpty: flag(facts.urlEmpty),
    requestedRouteMatch: flag(facts.requestedRouteMatch),
    frameLive: flag(facts.frameLive),
    frameUrlEmpty: flag(facts.frameUrlEmpty),
    frameRequestedRouteMatch: flag(facts.frameRequestedRouteMatch),
    httpStatus: number(facts.httpStatus, 100, 599),
    requestedRouteKind: ['profile', 'post', 'other'].includes(facts.requestedRouteKind)
      ? facts.requestedRouteKind
      : null,
    network:
      network !== null && typeof network === 'object' && !Array.isArray(network)
        ? {
            enableReady: flag(network.enableReady),
            enableReadyAtWatch: flag(network.enableReadyAtWatch),
            ambiguous: flag(network.ambiguous),
            requestObserved: flag(network.requestObserved),
            responseObserved: flag(network.responseObserved),
            extraInfoObserved: flag(network.extraInfoObserved),
            frameCommitObserved: flag(network.frameCommitObserved),
            loadingFailedObserved: flag(network.loadingFailedObserved),
          }
        : null,
  };
}

export function failureWords(facts: BrowserCommandFailure): string {
  const pending =
    facts.reason === 'load_pending_at_stop'
      ? `pending=true; url_empty=${facts.urlEmpty ?? 'unknown'}; requested_route_match=${facts.requestedRouteMatch ?? 'unknown'}; `
      : '';
  const navigation =
    facts.reason === 'navigation_incomplete'
      ? `navigation_started=${facts.navigationStarted}; conflicting_start=${facts.conflictingStart}; ` +
        `commit_observed=${facts.commitObserved}; commit_admitted=${facts.commitAdmitted}; load_settled=${facts.loadSettled}; ` +
        `url_empty=${facts.urlEmpty ?? 'unknown'}; requested_route_match=${facts.requestedRouteMatch ?? 'unknown'}; ` +
        `frame_live=${facts.frameLive ?? 'unknown'}; frame_url_empty=${facts.frameUrlEmpty ?? 'unknown'}; ` +
        `frame_requested_route_match=${facts.frameRequestedRouteMatch ?? 'unknown'}; http_status=${facts.httpStatus ?? 'unknown'}; ` +
        `requested_route_kind=${facts.requestedRouteKind}; observer_enable_ready=${facts.network?.enableReady ?? 'unknown'}; ` +
        `observer_ready_at_watch=${facts.network?.enableReadyAtWatch ?? 'unknown'}; observer_ambiguous=${facts.network?.ambiguous ?? 'unknown'}; ` +
        `observed_document_request=${facts.network?.requestObserved ?? 'unknown'}; observed_document_response=${facts.network?.responseObserved ?? 'unknown'}; ` +
        `observed_extra_info=${facts.network?.extraInfoObserved ?? 'unknown'}; observed_frame_commit=${facts.network?.frameCommitObserved ?? 'unknown'}; ` +
        `observed_loading_failure=${facts.network?.loadingFailedObserved ?? 'unknown'}; `
      : '';
  return (
    `Browser failure: host_${facts.op}; reason=${facts.reason}; request=${facts.requestId}; ` +
    `generation=${facts.generation}; invocation=${facts.invocation}; document=${facts.document}; ` +
    `document_changed=${facts.documentChanged}; contents_destroyed=${facts.contentsDestroyed}; ` +
    `frame_destroyed=${facts.frameDestroyed ?? 'unknown'}; frame_detached=${facts.frameDetached ?? 'unknown'}; ` +
    `loading=${facts.loading ?? 'unknown'}; ${pending}${navigation}native_error=${facts.nativeError ?? 'unknown'}.`
  );
}
