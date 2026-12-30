// Something the server keeps under one address: what holds now, and a change of it.
import { useEffect, useRef, useState } from 'react';
import { isProblem, useSpaced, type Problem } from 'muselens-ui';
import { change, get } from './api';

/** The answer to a change is what holds after it. */
export function useKept<T>(address: string) {
  const [facts, setFacts] = useState<T>();
  const [problem, setProblem] = useState<Problem>();
  const [refused, setRefused] = useState<Problem>();
  const [waiting, setWaiting] = useState(0);
  const line = useRef<Promise<unknown>>(Promise.resolve());
  const attempt = async (asks: () => Promise<T>, tell: (problem: Problem | undefined) => void) => {
    try {
      setFacts(await asks());
      setProblem(undefined);
      tell(undefined);
      return true;
    } catch (error) {
      if (!isProblem(error)) throw error;
      tell(error);
      return false;
    }
  };
  // In one line with the changes, so that no earlier answer comes after a later one.
  const inLine = (asks: () => Promise<boolean>) => {
    const next = line.current.then(asks);
    line.current = next;
    return next;
  };
  const read = useSpaced(async () => void (await inLine(() => attempt(() => get<T>(address), setProblem))));
  useEffect(() => read(), [read]);
  /** `under`: the part of the address that this change goes to. */
  const send = async (body: Record<string, unknown>, under = '') => {
    setWaiting((all) => all + 1);
    const done = await inLine(() => attempt(() => change<T>('POST', address + under, body), setRefused));
    setWaiting((all) => all - 1);
    // Something is not as the page showed it.
    if (!done) read();
    return done;
  };
  return { facts, problem, refused, busy: waiting > 0, read, send };
}
