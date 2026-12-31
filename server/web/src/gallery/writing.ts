// Changing the caption of a photo: what the owner types, asks for or chooses.
import { useEffect, useRef, useState } from 'react';
import { isProblem, type Problem } from 'muselens-ui';
import type { CaptionLength, PhotoCaption, PhotoDetail } from '../../../generated/web-v1';
import { change } from '../base/api';
import { photoPath } from './data';
import { drafts } from './drafts';

const MOST_WORDS = 600;
/** The words of `now` in pieces. Those that `before` does not have, in its order, are new. */
export function difference(before: string, now: string): { text: string; fresh: boolean }[] {
  const [a, b] = [before.split(/\s+/), now.split(/(?<=\s)(?=\S)/)];
  if (a.length > MOST_WORDS || b.length > MOST_WORDS) return [{ text: now, fresh: false }];
  // How many words both have in common from here on.
  const common = Array.from({ length: a.length + 1 }, () => new Uint16Array(b.length + 1));
  const bare = (word: string) => word.replace(/[\s.,;:]+$/, '');
  const same = (i: number, j: number) => bare(a[i]!) === bare(b[j]!);
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      common[i]![j] = same(i, j) ? common[i + 1]![j + 1]! + 1 : Math.max(common[i + 1]![j]!, common[i]![j + 1]!);
  const pieces: { text: string; fresh: boolean }[] = [];
  let i = 0;
  b.forEach((word, j) => {
    while (i < a.length && !same(i, j) && common[i + 1]![j]! >= common[i]![j + 1]! && common[i]![j]! > 0) i++;
    const fresh = !(i < a.length && same(i, j));
    if (!fresh) i++;
    const last = pieces.at(-1);
    if (last?.fresh === fresh) last.text += word;
    else pieces.push({ text: word, fresh });
  });
  return pieces;
}

/** The text is measured when the typing pauses. */
const TYPED = 400;
/** How long a text is for a model that is trained with it. Nothing while that is not known. */
export function useLength(text: string) {
  const [length, setLength] = useState<CaptionLength>();
  useEffect(() => {
    let old = false;
    const timer = setTimeout(async () => {
      try {
        const now = await change<CaptionLength>('POST', '/web/v1/captions/length', { text });
        if (!old) setLength(now);
      } catch (error) {
        // An older number would be wrong, and saving does not need any.
        if (!isProblem(error)) throw error;
        if (!old) setLength(undefined);
      }
    }, TYPED);
    return () => {
      old = true;
      clearTimeout(timer);
    };
  }, [text]);
  return length;
}

export type Shown = {
  photo: PhotoDetail;
  editing: boolean;
  onEditing: (editing: boolean) => void;
  onChanged: (photo: PhotoDetail) => void;
  readAgain: () => Promise<void>;
};

export function useCaption({ photo, editing, onEditing, onChanged, readAgain }: Shown) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem>();
  const current = photo.caption;
  const [text, setText] = useState(() => drafts.get(photo.id) ?? current?.text ?? '');
  const area = useRef<HTMLTextAreaElement>(null);
  const shownNow = useRef(true);
  useEffect(() => {
    shownNow.current = true;
    return () => void (shownNow.current = false);
  }, []);
  useEffect(() => {
    if (!editing) return;
    const draft = drafts.get(photo.id);
    if (draft === undefined) drafts.began(photo.id, current?.id ?? null);
    setText(draft ?? current?.text ?? '');
    area.current?.focus();
    // The text of the owner stays, also when another caption counts by now.
  }, [editing, photo.id]);
  useEffect(() => {
    // After a refusal the owner has seen what counts now.
    if (editing && !busy && drafts.since(photo.id) === undefined) drafts.began(photo.id, current?.id ?? null);
  });

  const send = async (method: 'PUT' | 'POST', step: string, content: Record<string, unknown>) => {
    if (busy) return false;
    setBusy(true);
    setProblem(undefined);
    try {
      onChanged(await change<PhotoDetail>(method, photoPath(photo.id, `/caption${step}`), content));
      return true;
    } catch (error) {
      if (!isProblem(error)) throw error;
      setProblem(error);
      // What counts now is shown beside what the owner wrote.
      if (error.code === 'caption_changed') {
        await readAgain();
        drafts.began(photo.id, undefined);
      }
      return false;
    } finally {
      setBusy(false);
    }
  };
  const shown = { shown: current?.id ?? null };
  const choose = (caption: PhotoCaption) => send('PUT', '/current', { ...shown, caption: caption.id });
  const save = async () => {
    if (!(await send('PUT', '', { shown: drafts.since(photo.id) ?? null, text: text.trim() }))) return;
    drafts.delete(photo.id);
    // Another photo may be open by now, and its text is not done.
    if (shownNow.current) onEditing(false);
  };
  const cancel = () => {
    drafts.delete(photo.id);
    onEditing(false);
  };
  return {
    busy,
    problem,
    text,
    area,
    type: (next: string) => {
      setText(next);
      drafts.set(photo.id, next);
    },
    /** A computer writes a new one, or does not any more. */
    write: (wanted: boolean) => send('POST', wanted ? '/job' : '/job/cancel', {}),
    choose,
    save,
    cancel,
  };
}
