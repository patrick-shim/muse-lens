// Something the server keeps under one address: what holds now, and a change of it.
import { useEffect, useRef, useState } from 'react';
import { isProblem, requestProblem, useSpaced, type Problem } from 'muselens-ui';
import { change, get } from './api';

/** Reads it over and over while `when`, besides what events and the owner ask for. */
export function useEvery(read: () => void, pause: number, when = true) {
  useEffect(() => {
    if (!when) return;
    const timer = setInterval(() => !document.hidden && read(), pause);
    return () => clearInterval(timer);
  }, [read, pause, when]);
}

/** What holds now. Without `opens` this address of the server has it not, and it is never asked. */
export function useFacts<T>(address: string, opens = true) {
  const [facts, setFacts] = useState<T>();
  const [readAt, setReadAt] = useState<Date>();
  const [problem, setProblem] = useState<Problem>();
  const latest = useRef<T>(undefined);
  const line = useRef<Promise<unknown>>(Promise.resolve());
  const attempt = async (asks: () => Promise<T>, tell: (problem: Problem | undefined) => void) => {
    try {
      latest.current = await asks();
      setFacts(latest.current);
      setReadAt(new Date());
      setProblem(undefined);
      tell(undefined);
      return true;
    } catch (error) {
      if (!isProblem(error)) throw error;
      tell(error);
      return false;
    }
  };
  /** One after another, so that no earlier answer comes after a later one. */
  const inLine = (asks: () => Promise<T>, tell: (problem: Problem | undefined) => void) => {
    const next = line.current.then(() => attempt(asks, tell));
    // One that broke does not hold up the others.
    line.current = next.catch(() => undefined);
    return next;
  };
  const read = useSpaced(async () => {
    if (opens) await inLine(() => get<T>(address), setProblem);
  });
  // Not before, or the first real reading would wait for the pause after an empty one.
  useEffect(() => {
    if (opens) read();
  }, [read, opens]);
  return { facts, readAt, problem, read, latest, inLine };
}

type Body = Record<string, unknown>;

/** The answer to a change is what holds after it. */
export function useKept<T>(address: string, opens = true) {
  const { facts, problem, read, latest, inLine } = useFacts<T>(address, opens);
  const [refused, setRefused] = useState<Problem>();
  const [waiting, setWaiting] = useState(0);
  /**
   * `under`: the part of the address that this change goes to. A body that is made from the facts
   * gets what the server said last, not what the page showed at the press.
   */
  const send = async (body: Body | ((facts: T | undefined) => Body), under = '') => {
    setWaiting((all) => all + 1);
    try {
      const asks = () => change<T>('POST', address + under, typeof body === 'function' ? body(latest.current) : body);
      const done = await inLine(asks, setRefused);
      // Something is not as the page showed it.
      if (!done) read();
      return done;
    } finally {
      setWaiting((all) => all - 1);
    }
  };
  return { facts, problem, refused, busy: waiting > 0, read, send, forgive: () => setRefused(undefined) };
}

/** One press that sends something, and why that did not work. `done` comes after either. */
export function usePress(done: () => void = () => {}) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string>();
  const press = async (asks: () => Promise<unknown>) => {
    setBusy(true);
    setFailed(undefined);
    try {
      await asks();
      return true;
    } catch (error) {
      if (!isProblem(error)) throw error;
      setFailed(requestProblem(error.code).title);
      return false;
    } finally {
      setBusy(false);
      done();
    }
  };
  return { busy, failed, press };
}
