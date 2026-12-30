import { useEffect, useState } from 'react';

/** The present time. It moves on every so many milliseconds, so words such as "5 min ago" stay true, and stands while `moving` is not. */
export function useNow(every: number, moving = true) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!moving) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), every);
    return () => clearInterval(timer);
  }, [every, moving]);
  return now;
}
