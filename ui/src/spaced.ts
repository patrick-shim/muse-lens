import { useEffect, useRef } from 'react';

/** Shortest time between two readings, however many events arrive. */
const SPACING = 1_500;
/** Read again after this long even without an event. */
const IDLE = 60_000;

/**
 * One reading at a time. A request during a reading is answered by one more after it.
 * `soon` is for what the owner just did, which does not wait for the spacing.
 */
export function useSpaced(read: () => Promise<void>): (soon?: boolean) => void {
  const current = useRef(read);
  current.current = read;
  const state = useRef({
    busy: false,
    again: false,
    soon: false,
    last: 0,
    timer: undefined as ReturnType<typeof setTimeout> | undefined,
  });
  const ask = useRef((soon = false) => {
    const s = state.current;
    if (s.busy) {
      s.again = true;
      s.soon ||= soon;
      return;
    }
    if (s.timer) {
      if (!soon) return;
      clearTimeout(s.timer);
    }
    s.timer = setTimeout(
      async () => {
        s.timer = undefined;
        s.busy = true;
        s.again = false;
        s.soon = false;
        s.last = Date.now();
        try {
          await current.current();
        } finally {
          s.busy = false;
          if (s.again) ask.current(s.soon);
        }
      },
      soon ? 0 : Math.max(0, s.last + SPACING - Date.now()),
    );
  });
  useEffect(() => {
    const idle = setInterval(() => !document.hidden && ask.current(), IDLE);
    return () => {
      clearInterval(idle);
      clearTimeout(state.current.timer);
      state.current.timer = undefined;
    };
  }, []);
  return ask.current;
}
