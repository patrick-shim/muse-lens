// Reaching the search with the keyboard, and the next page by scrolling.
import { useEffect, useRef } from 'react';

/** Ctrl+F or Command+F goes to the search of the element that carries the reference. */
export function useFindKey() {
  const finder = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const find = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() !== 'f' || !(event.ctrlKey || event.metaKey)) return;
      const input = finder.current?.querySelector('input');
      if (!input || document.querySelector('dialog[open]')) return;
      event.preventDefault();
      input.focus();
      input.select();
    };
    addEventListener('keydown', find);
    return () => removeEventListener('keydown', find);
  }, []);
  return finder;
}

/** The next page arrives when the end of the list comes near. The element there carries the reference. */
export function useNearEnd(shown: number, next: string | null | undefined, onNear: () => void) {
  const end = useRef<HTMLDivElement>(null);
  const more = useRef(onNear);
  more.current = onNear;
  useEffect(() => {
    const element = end.current;
    if (!element || !next) return;
    const watch = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        watch.disconnect();
        more.current();
      },
      { rootMargin: '600px' },
    );
    watch.observe(element);
    return () => watch.disconnect();
  }, [shown, next]);
  return end;
}
