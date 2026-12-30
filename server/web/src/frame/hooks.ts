// What the frame listens to and sends.
import { useEffect, useRef, useState } from 'react';
import type { Profile } from '../../../generated/web-v1';
import { isProblem, profiles, signOut } from '../base/api';
import { usePress } from '../base/kept';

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

/** As the server compares what is looked for. */
export const plain = (text: string) => text.normalize('NFC').toLowerCase();
/** A name may be written the way Instagram shows it. */
export const wordsOf = (text: string) => plain(text.trim().replace(/^@/, ''));

/** Some profiles whose name or folder has these words, as `wordsOf` gives them. */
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
  // Until the answer to these words is here, what others found stays only where it fits. Else
  // the key for opening the first one would open somebody else.
  return found.filter(({ username, folder }) => plain(username).includes(words) || plain(folder ?? '').includes(words));
}

export function useSignOut() {
  const { busy, failed, press } = usePress();
  return { busy, failed, send: () => void press(signOut) };
}
