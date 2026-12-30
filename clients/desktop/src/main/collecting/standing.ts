/** Whether anything goes on in the host, for whoever must not touch it meanwhile. */
import { isActive } from '../../host/base/run-presentation';
import type { Host, HostState } from '../../host/base/types';

/** Work goes on or waits. */
export function works(host: Host | undefined) {
  const run = host?.controller.state.run;
  return !!run && (isActive(run) || run.retryAt !== undefined);
}

/** No work goes on, and nothing is asked about the connection. Work that rests does not mind a question. */
export const quiet = (state: HostState | undefined) =>
  state !== undefined && !['checking', 'enrolling'].includes(state.connection.phase) && !isActive(state.run);
