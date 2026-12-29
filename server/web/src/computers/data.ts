// The connected computers and those that ask. Asked often, as somebody stands before the new
// computer and waits; no event tells of it.
import { useEffect, useState } from 'react';
import { isProblem, plainName, useSpaced, type Problem } from 'muselens-ui';
import type { Computers } from '../../../generated/web-v1';
import { change, get } from '../base/api';

const ADDRESS = '/web/v1/computers';
const OPEN = 2_000;
const ELSEWHERE = 6_000;

const named = (facts: Computers): Computers => ({
  ...facts,
  waiting: facts.waiting.map((one) => ({ ...one, name: plainName(one.name) })),
  computers: facts.computers.map((one) => ({ ...one, name: plainName(one.name) })),
});

/** `open`: the screen of the computers is shown. */
export function useComputers(atHome: boolean, open: boolean) {
  const [facts, setFacts] = useState<Computers>();
  const [problem, setProblem] = useState<Problem>();
  const [refused, setRefused] = useState<Problem>();
  const [busy, setBusy] = useState(false);
  const attempt = async (asks: () => Promise<Computers>, tell: (problem: Problem | undefined) => void) => {
    try {
      setFacts(named(await asks()));
      setProblem(undefined);
      tell(undefined);
    } catch (error) {
      if (!isProblem(error)) throw error;
      tell(error);
    }
  };
  // It is about the last press here, not about the next visit.
  useEffect(() => setRefused(undefined), [open]);
  const read = useSpaced(() => attempt(() => get<Computers>(ADDRESS), setProblem));
  useEffect(() => {
    if (!atHome) return;
    const look = () => !document.hidden && read();
    look();
    const timer = setInterval(look, open ? OPEN : ELSEWHERE);
    return () => clearInterval(timer);
  }, [atHome, open, read]);
  const send = async (path: string, body: Record<string, unknown> = {}) => {
    if (busy) return;
    setBusy(true);
    await attempt(() => change<Computers>('POST', `${ADDRESS}/${path}`, body), setRefused);
    setBusy(false);
    // Also after a refusal: something is not as the page showed it.
    read();
  };
  return { facts, problem, refused, busy, read, send };
}
export type ComputersNow = ReturnType<typeof useComputers>;
