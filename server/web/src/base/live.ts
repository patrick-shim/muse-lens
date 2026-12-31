// Keeps what the screens show current: the event stream says that something changed, and
// the page reads it again.
import { useCallback, useEffect, useRef, useState } from 'react';
import { isProblem } from 'muselens-ui';
import type { Event as ServerEvent, Maintenance, Progress, ServerUpdate, Session } from '../../../generated/web-v1';
import { change, get } from './api';
import { useEvery, useFacts, usePress } from './kept';

/** Longest wait before the next try to connect. */
const LONGEST_RETRY = 30_000;

/** How often a page without a session looks whether there is one again. */
const SIGNED_OUT = 5_000;

export type Connection = 'connecting' | 'live' | 'lost' | 'signed_out';

/** Calls `onChange` for events and whenever the stream opens, when everything may be old. */
export function useEvents(onChange: (kind: 'all' | ServerEvent['kind']) => void) {
  const [connection, setConnection] = useState<Connection>('connecting');
  const handler = useRef(onChange);
  handler.current = onChange;
  const renewing = useRef<() => unknown>(() => {});
  /** Connects anew, where a stream is open or seems to be. */
  const renew = useCallback(() => void renewing.current(), []);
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
        void why();
      };
    };
    const why = () =>
      get('/web/v1/session').then(
        () => again(),
        (error: unknown) => {
          if (isProblem(error) && error.status === 401) {
            setConnection('signed_out');
            delay = 1_000;
            // The owner may sign in again in another window.
            clearTimeout(retry);
            if (!ended && !document.hidden) retry = setTimeout(why, SIGNED_OUT);
          } else again();
        },
      );
    const again = () => {
      // It may have connected meanwhile, as when the owner came back to the page.
      if (ended || source || document.hidden) return;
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
    renewing.current = () => source && !document.hidden && connect();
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
  return { connection, renew };
}

/** How soon a reading that did not work is tried again. */
const ASKED_AGAIN = 5_000;

/**
 * Tries again what could not be read. Without an event nothing else would ask for a minute. After
 * signing in again in another window this one goes on as well.
 */
export function useRecovery({ failed, unreachable, renew, read }: { failed: boolean; unreachable: boolean; renew: () => void; read: (() => void)[] }) {
  const reads = useRef(read);
  reads.current = read;
  useEffect(() => {
    if (!failed) return;
    const timer = setInterval(() => !document.hidden && reads.current.forEach((one) => one()), ASKED_AGAIN);
    return () => clearInterval(timer);
  }, [failed]);
  // A stream may be dead without a word, as when a VPN was off for a while.
  const wasAway = useRef(false);
  useEffect(() => {
    if (wasAway.current && !unreachable) renew();
    wasAway.current = unreachable;
  }, [unreachable, renew]);
}

export function useProgress() {
  const { facts: progress, readAt, problem, read } = useFacts<Progress>('/web/v1/progress');
  return { progress, readAt, problem, read };
}

/** Who is signed in and what this address opens. Nothing of it changes while the page is open. */
export function useSession(live: boolean) {
  const [session, setSession] = useState<Session>();
  useEffect(() => {
    get<Session>('/web/v1/session').then(setSession, (error: unknown) => {
      // The other readings already say that the server is away or the session over.
      if (!isProblem(error)) throw error;
    });
  }, [live]);
  return session;
}

/** While something moves, and an update comes with no event, look this often. */
const UPDATING = 5_000;

// Neither of the two tells its problem: the other readings already say that the server is away or
// the session over.
export function useMaintenance() {
  const { facts: maintenance, read } = useFacts<Maintenance>('/web/v1/maintenance');
  useEvery(read, UPDATING, maintenance !== undefined && maintenance.state !== 'working');
  return { maintenance, read };
}

export function useUpdate() {
  const { facts: update, read } = useFacts<ServerUpdate>('/web/v1/update');
  useEvery(read, UPDATING, Boolean(update?.state) && update?.state !== 'up_to_date');
  return { update, read };
}

/** Sends that everything stops or goes on, and says when that did not work. */
export function useWish(done: () => void) {
  const { busy, failed, press } = usePress(done);
  const send = (stop: boolean) => press(() => change<Maintenance>('POST', '/web/v1/maintenance', { stop }));
  return { send, busy, failed };
}

/** Sends the answer and says when that did not work. */
export function useAnswer(update: ServerUpdate, done: () => void) {
  const { busy, failed, press } = usePress(done);
  // The answer is taken by the next pass of the updater, a moment later.
  const [agreed, setAgreed] = useState<number>();
  const build = update.next?.build;
  const send = async () => {
    if (build === undefined) return;
    if (await press(() => change<ServerUpdate>('POST', '/web/v1/update/agree', { build }))) setAgreed(build);
  };
  return { send, busy, failed, agreed: agreed !== undefined && agreed === build };
}
