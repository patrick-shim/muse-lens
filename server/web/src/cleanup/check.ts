// The check of the whole NAS as the server tells of it, and the answers of the owner.
import { useEffect, useRef, useState } from 'react';
import { isProblem, useSpaced, type Problem } from 'muselens-ui';
import type { ArchiveCheck, CheckSchedule } from '../../../generated/web-v1';
import { change, get } from '../base/api';

const ADDRESS = '/web/v1/archive-check';
/** No event tells of the check, so it is asked: often while one runs. */
const MOVES = 2_000;
const RESTS = 15_000;

export function useArchiveCheck() {
  const [check, setCheck] = useState<ArchiveCheck>();
  const [problem, setProblem] = useState<Problem>();
  const [refused, setRefused] = useState<Problem>();
  const [waiting, setWaiting] = useState(0);
  const latest = useRef<ArchiveCheck>(undefined);
  const line = useRef<Promise<unknown>>(Promise.resolve());
  const attempt = async (asks: () => Promise<ArchiveCheck>, tell: (problem: Problem | undefined) => void) => {
    try {
      latest.current = await asks();
      setCheck(latest.current);
      tell(undefined);
      setProblem(undefined);
      return true;
    } catch (error) {
      if (!isProblem(error)) throw error;
      tell(error);
      return false;
    }
  };
  const read = useSpaced(async () => void (await attempt(() => get<ArchiveCheck>(ADDRESS), setProblem)));
  useEffect(() => read(), [read]);
  const moves = Boolean(check?.running);
  useEffect(() => {
    const timer = setInterval(() => !document.hidden && read(), moves ? MOVES : RESTS);
    return () => clearInterval(timer);
  }, [moves, read]);
  /** One after another. Leaving a field by a press on something else sends two at once. */
  const inLine = (path: string, body: () => Record<string, unknown>) => {
    setWaiting((all) => all + 1);
    const next = line.current.then(async () => {
      const done = await attempt(() => change<ArchiveCheck>('POST', `${ADDRESS}/${path}`, body()), setRefused);
      setWaiting((all) => all - 1);
      // Also after a refusal: something is not as the page showed it.
      if (!done) read();
      return done;
    });
    line.current = next;
    return next;
  };
  const send = (path: string, body: Record<string, unknown>) => inLine(path, () => body);
  /** On top of what the server said last, not of what the page showed at the press. */
  const plan = (part: Partial<CheckSchedule>) => inLine('schedule', () => ({ schedule: { ...latest.current?.schedule, ...part } }));
  return { check, problem, refused, busy: waiting > 0, read, send, plan };
}
export type Send = ReturnType<typeof useArchiveCheck>['send'];
export type Plan = ReturnType<typeof useArchiveCheck>['plan'];
