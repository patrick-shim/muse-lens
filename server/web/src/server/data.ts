// What was changed on the server, newest first.
import type { Audit } from '../../../generated/web-v1';
import { useFacts } from '../base/kept';

export function useChanges() {
  const { facts, problem, read } = useFacts<Audit>('/web/v1/audit');
  return { events: facts?.events, problem, read: () => read(true) };
}
