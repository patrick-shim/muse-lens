// A list that could not be read. While the whole server is away the top of the page says so, once.
import { createContext, useContext, useEffect, useRef } from 'react';
import { Button, Notice, ProblemNotice, requestProblem, type Problem } from 'muselens-ui';
import { say } from '../words/say';

/** Whether the server answers and knows who asks. */
export const Reached = createContext(true);

/** Reads again as soon as the server is back. */
export function useAgain(failed: boolean, again: () => void) {
  const reached = useContext(Reached);
  const latest = useRef({ failed, again });
  latest.current = { failed, again };
  const before = useRef(reached);
  useEffect(() => {
    if (reached && !before.current && latest.current.failed) latest.current.again();
    before.current = reached;
  }, [reached]);
  return reached;
}

export function NotRead({ problem, again }: { problem: Problem | undefined; again: () => void }) {
  const reached = useAgain(problem !== undefined, again);
  if (!problem || (!reached && (problem.code === 'network' || problem.status === 401))) return null;
  return (
    <Notice
      tone="warn"
      title={requestProblem(problem.code).title}
      actions={
        <Button icon="refresh-cw" onClick={again}>
          {say('Read again')}
        </Button>
      }
    />
  );
}

/** Goes on with a list before its end comes into view. The element there carries the reference. */
export function useEnd({ more, problem, readMore }: { more: boolean; problem: Problem | undefined; readMore: () => void }, ahead: number) {
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const element = end.current;
    if (!element || !more || problem) return;
    const watch = new IntersectionObserver(([seen]) => seen?.isIntersecting && readMore(), { rootMargin: `${ahead}px` });
    watch.observe(element);
    return () => watch.disconnect();
  });
  return end;
}

/** Why something was refused, in the words of the server. */
export function Refused({ problem }: { problem: Problem | undefined }) {
  const words = problem && requestProblem(problem.code);
  return words && <ProblemNotice tone="warn" words={words} />;
}
