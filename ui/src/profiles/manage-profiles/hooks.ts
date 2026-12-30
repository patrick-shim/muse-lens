// Reaching the search with the keyboard, the next page by scrolling, and what is open.
import { useEffect, useRef, useState } from 'react';
import type { Profile } from '../../../../server/generated/web-v1';
import type { Editing } from './form';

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

const isProfile = (editing: Editing | undefined): editing is Profile => editing !== undefined && 'id' in editing;

/** The open profile or the form for a new one. A program that knows which it is has the last word. */
export function useEditing({ adding, opened, onOpened }: { adding?: boolean; opened?: Profile | undefined; onOpened?: (profile: Profile | undefined) => void }) {
  const [editing, setEditing] = useState<Editing | undefined>(adding ? { newName: '' } : opened);
  useEffect(() => {
    if (onOpened) setEditing((now) => (opened?.id === (isProfile(now) ? now.id : undefined) ? now : opened));
    // Only another profile matters, not another reading of the same.
  }, [opened?.id]);
  const open = (next: Editing | undefined) => {
    setEditing(next);
    onOpened?.(isProfile(next) ? next : undefined);
  };
  return [editing, open] as const;
}
