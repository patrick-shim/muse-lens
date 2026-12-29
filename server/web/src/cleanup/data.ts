// What the cleanup reads: lists that go on, and that are read again while files of them move.
import { useCallback, useEffect, useRef, useState } from 'react';
import { isProblem, type Problem } from 'muselens-ui';
import type { CleanupAnswer, TrashedPhoto } from '../../../generated/web-v1';
import { change, get } from '../base/api';

export const VIEWS = ['same', 'similar', 'trash', 'nas'] as const;
export type View = (typeof VIEWS)[number];
export const viewOf = (search: string): View =>
  VIEWS.find((view) => view === new URLSearchParams(search).get('view')) ?? 'same';

const PAGE = 30;
const LARGEST_PAGE = 100;
/** No event tells of files that move, so the list is asked. */
const ASKED_AGAIN = 3_000;

type Page = { total: number; next_cursor?: string | null };

export function usePages<P extends Page, T>(path: string, rows: (page: P) => T[], moves: (row: T) => boolean) {
  const [list, setList] = useState<{ page: P; rows: T[]; next?: string | undefined }>();
  const [problem, setProblem] = useState<Problem>();
  const [reading, setReading] = useState(false);
  // Only the answer to the latest question counts.
  const turn = useRef(0);
  const rowsOf = useRef(rows);

  /** Reads until there are `least` more rows than `before`. */
  const read = useCallback(
    async (least: number, before: T[] = [], from?: string) => {
      const mine = ++turn.current;
      setReading(true);
      try {
        let all = before;
        let cursor = from;
        let page: P;
        do {
          const left = least - (all.length - before.length);
          const query = new URLSearchParams({ limit: String(Math.min(LARGEST_PAGE, Math.max(1, left))) });
          if (cursor) query.set('cursor', cursor);
          page = await get<P>(`${path}?${query}`);
          if (mine !== turn.current) return;
          all = [...all, ...rowsOf.current(page)];
          cursor = page.next_cursor ?? undefined;
        } while (cursor && all.length - before.length < least);
        setList({ page, rows: all, next: cursor });
        setProblem(undefined);
      } catch (error) {
        if (!isProblem(error)) throw error;
        if (mine === turn.current) setProblem(error);
      } finally {
        if (mine === turn.current) setReading(false);
      }
    },
    [path],
  );
  useEffect(() => {
    void read(PAGE);
    return () => void turn.current++;
  }, [read]);

  /** The same rows as they are now. */
  const again = () => read(Math.max(PAGE, list?.rows.length ?? 0));
  // A reading that is slow is waited for. Otherwise the next one would always take its place.
  const latest = useRef(() => {});
  latest.current = () => void (reading || again());
  const moving = list?.rows.some(moves) ?? false;
  useEffect(() => {
    if (!moving) return;
    const timer = setInterval(() => !document.hidden && latest.current(), ASKED_AGAIN);
    return () => clearInterval(timer);
  }, [moving]);
  return {
    page: list?.page,
    rows: list?.rows,
    more: list?.next !== undefined,
    problem,
    reading,
    again,
    readMore: () => {
      if (!reading && !problem && list?.next) void read(PAGE, list.rows, list.next);
    },
  };
}
export type Pages<T> = Omit<ReturnType<typeof usePages<Page, T>>, 'page'>;

/** One change at a time, and why the last one was refused. */
export function useChange(after: () => Promise<void>) {
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState<Problem>();
  const run = async (change: () => Promise<unknown>) => {
    if (busy) return false;
    setBusy(true);
    setRefused(undefined);
    try {
      await change();
      return true;
    } catch (error) {
      if (!isProblem(error)) throw error;
      setRefused(error);
      return false;
    } finally {
      // Also after a refusal: something is not as the page showed it. Until the page shows how
      // it is now, nothing else is pressed.
      await after();
      setBusy(false);
    }
  };
  return { busy, refused, run };
}

const ask = (path: string, content: Record<string, unknown>) => change<CleanupAnswer>('POST', `/web/v1/${path}`, content);
/** What the owner may decide about files. */
export const changes = {
  keepOne: (photo: number, keep: number, trash: readonly number[]) => ask('duplicates/same/keep-one', { photo, keep, trash }),
  keepAll: (photo: number, places: readonly number[]) => ask('duplicates/same/keep-all', { photo, places }),
  different: (photos: readonly number[]) => ask('duplicates/similar/dismiss', { photos }),
  /** `last`: nothing of this photo stays on the NAS, and the owner knows. */
  toTrash: (photo: number, place: number, last: boolean) => ask('trash', { photo, place, last }),
  restore: (place: number) => ask('trash/restore', { place }),
  /** Nothing brings these files back. What the owner was told of them goes along: when it is not
   * so any more, nothing is deleted. */
  deleteForGood: (files: readonly TrashedPhoto[]) =>
    ask('trash/delete', {
      places: files.map((file) => file.place),
      files: files.length,
      bytes: files.reduce((sum, file) => sum + file.bytes, 0),
    }),
};
