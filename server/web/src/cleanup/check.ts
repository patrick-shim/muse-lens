// The check of the whole NAS as the server tells of it, and the answers of the owner.
import type { ArchiveCheck, CheckSchedule } from '../../../generated/web-v1';
import { useEvery, useKept } from '../base/kept';

/** No event tells of the check, so it is asked: often while one runs. */
const MOVES = 2_000;
const RESTS = 15_000;

export function useArchiveCheck() {
  const { facts: check, send: change, forgive: _, ...kept } = useKept<ArchiveCheck>('/web/v1/archive-check');
  useEvery(kept.read, check?.running ? MOVES : RESTS);
  const send = (path: string, body: Record<string, unknown>) => change(body, `/${path}`);
  /** Leaving a field by a press on something else sends two at once. */
  const plan = (part: Partial<CheckSchedule>) => change((now) => ({ schedule: { ...now?.schedule, ...part } }), '/schedule');
  return { ...kept, check, send, plan };
}
export type Send = ReturnType<typeof useArchiveCheck>['send'];
export type Plan = ReturnType<typeof useArchiveCheck>['plan'];
