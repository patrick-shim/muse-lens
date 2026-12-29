// Where the owner is in the gallery. The address says it, so that the back button and a link work.
import { useEffect, useRef, useState } from 'react';
import { fromAddress, toAddress, type Question } from './data';

/** A search starts when the typing pauses. */
const TYPED = 400;

export function usePlace() {
  const [{ photo: open, ...question }, setAddress] = useState(() => fromAddress(location.search));
  const [search, setSearch] = useState(question.words);
  const [editing, setEditing] = useState(false);

  const asked = useRef(question.words);
  asked.current = question.words;
  /** The browser is on its way back from a photo. */
  const closing = useRef(false);
  useEffect(() => {
    const back = () => {
      const now = fromAddress(location.search);
      closing.current = false;
      setAddress(now);
      // What is being typed stays, unless this is another search.
      if (now.words !== asked.current) setSearch(now.words);
    };
    addEventListener('popstate', back);
    return () => removeEventListener('popstate', back);
  }, []);
  const ask = (next: Partial<Question>) => {
    const now = { ...question, ...next };
    history.replaceState(null, '', toAddress(now));
    setAddress(now);
    scrollTo(0, 0);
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
    if (open) history.replaceState(history.state, '', address);
    else history.pushState({ opened: true }, '', address);
    setAddress({ ...question, photo });
    setEditing(edit);
  };
  const close = () => {
    if (closing.current) return;
    const last = open;
    closing.current = Boolean((history.state as { opened?: boolean } | null)?.opened);
    if (closing.current) history.back();
    else {
      history.replaceState(null, '', toAddress(question));
      setAddress(question);
    }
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
