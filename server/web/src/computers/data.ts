// The connected computers and those that ask. Asked often, as somebody stands before the new
// computer and waits; no event tells of it.
import { useEffect, useMemo } from 'react';
import { plainName } from 'muselens-ui';
import type { Computers } from '../../../generated/web-v1';
import { useEvery, useKept } from '../base/kept';

const OPEN = 2_000;
const ELSEWHERE = 6_000;

const named = (facts: Computers): Computers => ({
  ...facts,
  waiting: facts.waiting.map((one) => ({ ...one, name: plainName(one.name) })),
  computers: facts.computers.map((one) => ({ ...one, name: plainName(one.name) })),
});

/** `open`: the screen of the computers is shown. */
export function useComputers(atHome: boolean, open: boolean) {
  const { facts, send: change, forgive, ...kept } = useKept<Computers>('/web/v1/computers', atHome);
  const { read } = kept;
  useEvery(read, open ? OPEN : ELSEWHERE, atHome);
  useEffect(() => {
    // It is about the last press here, not about the next visit.
    forgive();
    if (open) read();
  }, [open, read]);
  const send = (path: string, body: Record<string, unknown> = {}) => change(body, `/${path}`);
  return { ...kept, facts: useMemo(() => facts && named(facts), [facts]), send };
}
export type ComputersNow = ReturnType<typeof useComputers>;
