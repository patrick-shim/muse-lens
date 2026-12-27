// Keeps what the screens show current: the event stream says that something changed, and
// the page reads it again.
import { useEffect, useRef, useState } from 'react';
import { isProblem, useSpaced, type Problem } from 'muselens-ui';
import type { Event as ServerEvent, Progress, ServerUpdate } from '../../generated/web-v1';
import { get } from './api';

/** Longest wait before the next try to connect. */
const LONGEST_RETRY = 30_000;

export type Connection = 'connecting' | 'live' | 'lost' | 'signed_out';

/** Calls `onChange` for events and whenever the stream opens, when everything may be old. */
export function useEvents(onChange: (kind: 'all' | ServerEvent['kind']) => void) {
  const [connection, setConnection] = useState<Connection>('connecting');
  const handler = useRef(onChange);
  handler.current = onChange;
  useEffect(() => {
    let source: EventSource | undefined;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let delay = 1_000;
    let ended = false;
    const close = () => {
      clearTimeout(retry);
      source?.close();
      source = undefined;
    };
    const connect = () => {
      close();
      source = new EventSource('/web/v1/events');
      source.onopen = () => {
        delay = 1_000;
        setConnection('live');
        handler.current('all');
      };
      source.onmessage = (message) => {
        const event = JSON.parse(message.data as string) as ServerEvent;
        handler.current(event.kind);
      };
      source.onerror = () => {
        // The browser would retry by itself, but not after a refusal, and it never says why.
        close();
        setConnection('lost');
        void get('/web/v1/session').then(
          () => again(),
          (error: unknown) => {
            if (isProblem(error) && error.status === 401) setConnection('signed_out');
            else again();
          },
        );
      };
    };
    const again = () => {
      if (ended || document.hidden) return;
      clearTimeout(retry);
      retry = setTimeout(connect, delay);
      delay = Math.min(delay * 2, LONGEST_RETRY);
    };
    // A page in the background holds no stream. Coming back, it connects and reads again.
    const visibility = () => {
      if (document.hidden) close();
      else {
        delay = 1_000;
        setConnection('connecting');
        connect();
      }
    };
    document.addEventListener('visibilitychange', visibility);
    window.addEventListener('online', visibility);
    if (!document.hidden) connect();
    return () => {
      ended = true;
      document.removeEventListener('visibilitychange', visibility);
      window.removeEventListener('online', visibility);
      close();
    };
  }, []);
  return connection;
}

export function useProgress() {
  const [progress, setProgress] = useState<Progress>();
  const [readAt, setReadAt] = useState<Date>();
  const [problem, setProblem] = useState<Problem>();
  const read = useSpaced(async () => {
    try {
      setProgress(await get<Progress>('/web/v1/progress'));
      setReadAt(new Date());
      setProblem(undefined);
    } catch (error) {
      if (isProblem(error)) setProblem(error);
      else throw error;
    }
  });
  useEffect(() => read(), [read]);
  return { progress, readAt, problem, read };
}

/** While something moves, and an update comes with no event, look this often. */
const UPDATING = 5_000;

export function useUpdate() {
  const [update, setUpdate] = useState<ServerUpdate>();
  const read = useSpaced(async () => {
    try {
      setUpdate(await get<ServerUpdate>('/web/v1/update'));
    } catch (error) {
      // The other readings already say that the server is away or the session over.
      if (!isProblem(error)) throw error;
    }
  });
  useEffect(() => read(), [read]);
  const moves = update?.state !== undefined && update.state !== null && update.state !== 'up_to_date';
  useEffect(() => {
    if (!moves) return;
    const timer = setInterval(() => !document.hidden && read(), UPDATING);
    return () => clearInterval(timer);
  }, [moves, read]);
  return { update, read };
}
