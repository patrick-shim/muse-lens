// Where the owner is in the gallery. The address says it, so that the back button and a link work.
import { useEffect, useRef, useState } from 'react';
import { back, go, held, usePlace } from '../base/place';
import { fromAddress, toAddress, type Question } from './data';

/** A search starts when the typing pauses. */
const TYPED = 400;

export function useQuestion() {
  const { query } = usePlace();
  const { photo: open, ...question } = fromAddress(query);
  const [search, setSearch] = useState(question.words);
  const [editing, setEditing] = useState(false);
  const { words: asked } = question;
  // What is being typed stays, unless this is another search.
  const typed = useRef(asked);
  useEffect(() => {
    if (typed.current !== asked) setSearch(asked);
    typed.current = asked;
  }, [asked]);
  /** The browser is on its way back from a photo. */
  const closing = useRef(false);
  useEffect(() => void (closing.current = false), [open]);

  /** Another view or folder is a step that one can take back. Typing is not. */
  const ask = (next: Partial<Question>) => {
    if (next.words !== undefined) typed.current = next.words;
    go(toAddress({ ...question, ...next }), { replace: Object.keys(next).join() === 'words' });
  };
  useEffect(() => {
    const words = search.trim();
    // Another list would close the photo that is looked at. It is asked for afterwards.
    if (words === question.words || open) return;
    const timer = setTimeout(() => ask({ words }), TYPED);
    return () => clearTimeout(timer);
  });

  const show = (photo: number, edit = false) => {
    const address = toAddress(question, photo);
    // The back button closes the photo, however many were looked at.
    if (open) go(address, { replace: true, held: held(), still: true });
    else go(address, { held: { opened: true }, still: true });
    setEditing(edit);
  };
  const close = () => {
    if (closing.current) return;
    const last = open;
    closing.current = Boolean(held()['opened']);
    if (closing.current) back();
    else go(toAddress(question), { replace: true, still: true });
    setEditing(false);
    // Where the owner stopped looking.
    setTimeout(() => {
      const tile = document.getElementById(`photo-${last}`);
      tile?.scrollIntoView({ block: 'nearest' });
      tile?.focus({ preventScroll: true });
    }, 60);
  };
  return { open, question, search, setSearch, editing, setEditing, ask, show, close };
}
