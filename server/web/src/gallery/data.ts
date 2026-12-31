// What the gallery reads: pages of a list that go on, how many photos each view holds, and
// the folders. The address of the page says which list it is, so that a link and the back
// button show the same.
import { useCallback, useEffect, useRef, useState } from 'react';
import { inEachLanguage, isProblem, type Problem } from 'muselens-ui';
import type {
  GalleryCounts,
  GalleryFolder,
  GalleryFolders,
  GalleryPage,
  GalleryPhoto,
  GalleryView,
  PhotoDetail,
} from '../../../generated/web-v1';
import { get } from '../base/api';
import { useAgain } from '../base/reading';
import { say } from '../words/say';

export type Question = { view: GalleryView; folder?: string | undefined; words: string };
export const VIEWS: Readonly<Record<GalleryView, { label: string; none: string }>> = inEachLanguage(() => ({
  today: { label: say('Today'), none: say('No photo was saved today yet') },
  week: { label: say('Last 7 days'), none: say('No photo was saved in the last 7 days') },
  month: { label: say('Last 30 days'), none: say('No photo was saved in the last 30 days') },
  all: { label: say('All'), none: say('No photo was saved yet') },
  without_caption: { label: say('Without a caption'), none: say('Every photo has a caption') },
  corrected: { label: say('Captions by hand'), none: say('No caption was written by hand') },
  added: { label: say('Added by hand'), none: say('No photo was added by hand') },
  removed: { label: say('Gone photos'), none: say('No photo is gone from the NAS') },
}));

export const photoPath = (id: number, step = '') => `/web/v1/photos/${id}${step}`;

/** Which list and which photo the address of the page means. */
export function fromAddress(query: URLSearchParams): Question & { photo?: number | undefined } {
  const view = query.get('view') ?? '';
  const photo = Number(query.get('photo'));
  return {
    view: Object.hasOwn(VIEWS, view) ? (view as GalleryView) : 'today',
    folder: query.get('folder') ?? undefined,
    words: query.get('q') ?? '',
    photo: Number.isSafeInteger(photo) && photo > 0 ? photo : undefined,
  };
}
export function toAddress({ view, folder, words }: Question, photo?: number) {
  const query = new URLSearchParams({ view });
  if (folder !== undefined) query.set('folder', folder);
  if (words) query.set('q', words);
  if (photo) query.set('photo', String(photo));
  return `/app/gallery?${query}`;
}

const known = (error: unknown): Problem => {
  if (isProblem(error)) return error;
  throw error;
};

function useList(question: Question) {
  const key = toAddress(question);
  const [list, setList] = useState<{ key: string; photos: GalleryPhoto[]; next?: string | undefined }>();
  const [problem, setProblem] = useState<Problem>();
  const [reading, setReading] = useState(false);
  // Only the answer to the latest question counts.
  const turn = useRef(0);
  const read = async (cursor?: string) => {
    const mine = ++turn.current;
    setReading(true);
    setProblem(undefined);
    const query = new URLSearchParams({ view: question.view });
    if (question.folder !== undefined) query.set('folder', question.folder);
    if (question.words) query.set('q', question.words);
    if (cursor) query.set('cursor', cursor);
    try {
      const page = await get<GalleryPage>(`/web/v1/photos?${query}`);
      if (mine !== turn.current) return;
      setList((before) => ({
        key,
        photos: cursor && before ? [...before.photos, ...page.photos] : page.photos,
        next: page.next_cursor ?? undefined,
      }));
    } catch (error) {
      if (mine === turn.current) setProblem(known(error));
    } finally {
      if (mine === turn.current) setReading(false);
    }
  };
  useEffect(() => {
    void read();
    return () => void turn.current++;
    // `key` is the whole question.
  }, [key]);
  const shown = list?.key === key ? list : undefined;
  return {
    photos: shown?.photos,
    /** What is left to read of this list. */
    more: shown?.next !== undefined,
    problem,
    reading,
    /** Nothing while the last reading did not work: `again` goes on from there. */
    readMore: () => {
      if (!reading && !problem && shown?.next) void read(shown.next);
    },
    again: () => void read(problem ? shown?.next : undefined),
    /** From the first photo on. */
    anew: () => void read(),
    /** Photos that went to the trash are not in the list any more. */
    drop: (gone: ReadonlySet<number>) =>
      setList((before) => before && { ...before, photos: before.photos.filter((one) => !gone.has(one.id)) }),
    /** After a caption was changed, the list says so too. */
    put: (photo: PhotoDetail) =>
      setList(
        (before) =>
          before && {
            ...before,
            photos: before.photos.map((one) => (one.id === photo.id ? { ...one, caption: photo.caption?.text ?? null } : one)),
          },
      ),
  };
}

/** Counting takes the database a second or two, so not at every photo that arrives. */
const COUNTED_AGAIN = 30_000;

/** `arrived` is any number that grows with the photos of today. */
function useCounts(arrived: number | undefined) {
  const [counts, setCounts] = useState<GalleryCounts>();
  const last = useRef(0);
  const read = useCallback(async () => {
    last.current = Date.now();
    try {
      setCounts(await get<GalleryCounts>('/web/v1/photos/counts'));
    } catch (error) {
      // The list itself says what is wrong. Without counts only the numbers are missing.
      known(error);
    }
  }, []);
  useEffect(() => {
    const timer = setTimeout(() => void read(), Math.max(0, last.current + COUNTED_AGAIN - Date.now()));
    return () => clearTimeout(timer);
  }, [arrived, read]);
  return { counts, count: read };
}

export function useFolders() {
  const [folders, setFolders] = useState<GalleryFolder[]>();
  const read = () =>
    void get<GalleryFolders>('/web/v1/photos/folders').then(
      (found) => setFolders(found.folders),
      (error: unknown) => void known(error),
    );
  useEffect(read, []);
  useAgain(!folders, read);
  return folders;
}

const ASKED_AGAIN = 5_000;

/** One photo with its captions. While a new caption is written it is read again. */
export function usePhoto(id: number) {
  const [photo, setPhoto] = useState<PhotoDetail>();
  const [failed, setFailed] = useState<{ id: number; problem: Problem }>();
  // An answer about a photo that was left meanwhile says nothing about this one.
  const latest = useRef(id);
  latest.current = id;
  const put = useCallback((found: PhotoDetail) => {
    if (found.id !== latest.current) return;
    setPhoto(found);
    setFailed(undefined);
  }, []);
  const read = useCallback(async () => {
    try {
      put(await get<PhotoDetail>(photoPath(id)));
    } catch (error) {
      const problem = known(error);
      if (id === latest.current) setFailed({ id, problem });
    }
  }, [id, put]);
  useEffect(() => void read(), [read]);
  const problem = failed?.id === id ? failed.problem : undefined;
  useAgain(problem !== undefined, () => void read());
  const shown = photo?.id === id ? photo : undefined;
  const waits = Boolean(shown?.request) || shown?.places.some((file) => file.moving) || (problem?.retryable ?? false);
  useEffect(() => {
    if (!waits) return;
    const timer = setInterval(() => !document.hidden && void read(), ASKED_AGAIN);
    return () => clearInterval(timer);
  }, [waits, read]);
  return { photo: shown, problem, setPhoto: put, read };
}

/** The list of a question with its numbers. `open` is the photo that is looked at. */
export function useGallery(question: Question, open: number | undefined, arrived: number | undefined) {
  const list = useList(question);
  const { counts, count: countAgain } = useCounts(arrived);
  // How many there were when the list was read.
  const [seen, setSeen] = useState<{ day: string; today: number }>();
  useEffect(() => {
    if (counts && seen === undefined) setSeen(counts);
  }, [counts, seen]);
  // Another list is read now, and has them.
  useEffect(() => setSeen(counts), [question.view, question.folder, question.words]);
  /** Photos that went to the trash while they were looked at. They leave the list afterwards. */
  const gone = useRef(new Set<number>());
  useEffect(() => {
    if (open || !gone.current.size) return;
    list.drop(gone.current);
    gone.current = new Set();
  }, [open]);
  return {
    list,
    counts,
    /** Photos of today that came since. After midnight all of them are new. */
    fresh: counts && seen ? counts.today - (seen.day === counts.day ? seen.today : 0) : 0,
    showFresh: () => {
      setSeen(counts);
      list.anew();
    },
    changed: (photo: PhotoDetail) => {
      list.put(photo);
      if (photo.places.length === 0 && question.view !== 'removed') gone.current.add(photo.id);
      void countAgain();
    },
  };
}

const CAPTIONS = 'gallery.captions';
/** Whether the captions stand below the photos. This browser remembers it. */
export function useShownCaptions() {
  const [shown, setShown] = useState(() => localStorage.getItem(CAPTIONS) !== 'off');
  const show = (on: boolean) => {
    setShown(on);
    localStorage.setItem(CAPTIONS, on ? 'on' : 'off');
  };
  return [shown, show] as const;
}
