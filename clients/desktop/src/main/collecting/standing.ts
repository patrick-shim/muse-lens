/** Whether anything goes on in the host, for whoever must not touch it meanwhile. */
import { isActive } from '../../host/base/run-presentation';
import type { Host, HostState } from '../../host/base/types';

/** Work goes on or waits. */
export function works(host: Host | undefined) {
  const run = host?.controller.state.run;
  return !!run && (isActive(run) || run.retryAt !== undefined);
}

/** No work goes on or waits, and nothing is asked about the connection. */
export const quiet = (state: HostState | undefined) =>
  state !== undefined && !state.run.retryAt && !['checking', 'enrolling'].includes(state.connection.phase) && !isActive(state.run);
