// What the frame listens to and sends.
import { useEffect, useRef, useState } from 'react';
import type { Profile } from '../../../generated/web-v1';
import { isProblem, profiles, signOut } from '../base/api';

/** `/` and the key of a system for searching, unless something is being typed. */
export function useFindKey(find: () => void) {
  const latest = useRef(find);
  latest.current = find;
  useEffect(() => {
    const pressed = (event: KeyboardEvent) => {
      const typing = event.target instanceof HTMLElement && event.target.matches('input, textarea, select');
      const asked = (event.key === '/' && !typing && !event.metaKey && !event.ctrlKey && !event.altKey) || (event.key.toLowerCase() === 'k' && (event.metaKey || event.ctrlKey));
      if (!asked || document.querySelector('dialog[open]')) return;
      event.preventDefault();
      latest.current();
    };
    addEventListener('keydown', pressed);
    return () => removeEventListener('keydown', pressed);
  }, []);
}

/** Asked for when the typing pauses. */
const TYPED = 200;
const FEW = 6;

/** Some profiles whose name or folder has these words. */
export function useFoundProfiles(words: string) {
  const [found, setFound] = useState<readonly Profile[]>([]);
  useEffect(() => {
    if (!words) return setFound([]);
    let wanted = true;
    const timer = setTimeout(() => {
      profiles.page(new URLSearchParams({ q: words })).then(
        (page) => wanted && setFound(page.profiles.slice(0, FEW)),
        (error: unknown) => {
          // The top of the page says it already when the server is away.
          if (!isProblem(error)) throw error;
        },
      );
    }, TYPED);
    return () => {
      wanted = false;
      clearTimeout(timer);
    };
  }, [words]);
  return found;
}

export function useSignOut() {
  const [busy, setBusy] = useState(false);
  const send = async () => {
    setBusy(true);
    try {
      await signOut();
    } finally {
      setBusy(false);
    }
  };
  return { busy, send };
}
