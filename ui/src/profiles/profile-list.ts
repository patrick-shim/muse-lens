// The profiles that match a search, as many pages as the owner has asked for.
import { useEffect, useRef, useState } from 'react';
import type { Profile } from '../../../server/generated/web-v1';
import { isProblem, type Problem, type ProfileRequests } from './requests';
import { useSpaced } from '../base/spaced';

export type ProfileFilter = '' | 'on' | 'paused' | 'archived';

type List = {
  /** Which search these rows answer. */
  key: string;
  profiles: Profile[];
  total: number;
  next: string | null | undefined;
};

const shows = (filter: ProfileFilter, profile: Profile) =>
  filter ? profile.state === filter : profile.state !== 'archived';

export function useProfiles(requests: ProfileRequests, search: string, filter: ProfileFilter) {
  const key = JSON.stringify([search, filter]);
  const [list, setList] = useState<List>();
  const [problem, setProblem] = useState<Problem>();
  const [loading, setLoading] = useState(false);
  const wanted = useRef({ key, search, filter, pages: 1 });
  if (wanted.current.key !== key) wanted.current = { key, search, filter, pages: 1 };
  const read = useSpaced(async () => {
    const asked = wanted.current;
    const { pages } = asked;
    setLoading(true);
    try {
      const profiles = new Map<number, Profile>();
      let cursor: string | null | undefined;
      let total = 0;
      for (let page = 0; page < pages; page++) {
        const query = new URLSearchParams();
        if (asked.search) query.set('q', asked.search);
        if (asked.filter) query.set('state', asked.filter);
        if (cursor) query.set('cursor', cursor);
        const answer = await requests.page(query);
        if (wanted.current !== asked) return read(true);
        for (const profile of answer.profiles) profiles.set(profile.id, profile);
        total = answer.total;
        cursor = answer.next_cursor;
        if (!cursor) break;
      }
      setList({ key: asked.key, profiles: [...profiles.values()], total, next: cursor });
      setProblem(undefined);
    } catch (error) {
      if (isProblem(error)) setProblem(error);
      else throw error;
    } finally {
      setLoading(false);
    }
  });
  useEffect(() => read(true), [read, key]);
  const old = list !== undefined && list.key !== key;
  return {
    /** While another search is on its way, its rows are those of the search before. */
    list: old && problem ? undefined : list,
    old,
    problem,
    loading,
    read,
    more: () => {
      wanted.current.pages += 1;
      read(true);
    },
    /** Show the answer of a change at once. */
    replace: (profile: Profile) =>
      setList((before) => {
        if (!before?.profiles.some((p) => p.id === profile.id)) return before;
        const kept = shows(filter, profile);
        return {
          ...before,
          total: before.total - (kept ? 0 : 1),
          profiles: before.profiles.flatMap((p) => (p.id !== profile.id ? [p] : kept ? [profile] : [])),
        };
      }),
  };
}
