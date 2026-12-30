// The collections of all computers: those that run or wait, and those that ended.
import { useEffect, useRef, useState } from 'react';
import { isProblem, useSpaced, type Problem } from 'muselens-ui';
import type { Cancelled, JobListItem, JobPage } from '../../../generated/web-v1';
import { change, get } from '../base/api';
import { address } from '../base/place';

const ADDRESS = '/web/v1/jobs';
/** So many can be ended with one request. */
const AT_ONCE = 50;
export type Asked = { view: 'now' | 'history'; profile: string | undefined };

export const waits = ({ state }: JobListItem) => state === 'queued' || state === 'paused';

/** `moved` changes whenever a collection begins, goes on or ends. */
export function useCollections({ view, profile }: Asked, moved: string) {
  const key = `${view} ${profile ?? ''}`;
  const [list, setList] = useState<{ key: string; jobs: JobListItem[]; left: readonly string[]; older: string | null }>();
  const [problem, setProblem] = useState<Problem>();
  const [refused, setRefused] = useState<Problem>();
  const [busy, setBusy] = useState(false);
  const wanted = useRef({ key, pages: 1 });
  if (wanted.current.key !== key) wanted.current = { key, pages: 1 };
  const read = useSpaced(async () => {
    const asked = wanted.current;
    try {
      const jobs = new Map<string, JobListItem>();
      let older: string | null = null;
      let left: readonly string[] = [];
      for (let page = 0; page < asked.pages; page++) {
        const answer: JobPage = await get<JobPage>(address(ADDRESS, { ...(view === 'history' && { view }), profile, older: older ?? undefined }));
        for (const job of answer.jobs) jobs.set(job.id, job);
        if (page === 0) left = answer.all_enabled_schedule?.skipped_profiles ?? [];
        older = answer.older;
        if (!older) break;
      }
      if (wanted.current !== asked) return read(true);
      setList({ key: asked.key, jobs: [...jobs.values()], left, older });
      setProblem(undefined);
    } catch (error) {
      if (!isProblem(error)) throw error;
      setProblem(error);
    }
  });
  useEffect(() => read(true), [read, key]);
  useEffect(() => read(), [read, moved]);
  const send = async (asks: () => Promise<unknown>) => {
    setBusy(true);
    setRefused(undefined);
    try {
      await asks();
    } catch (error) {
      if (!isProblem(error)) throw error;
      setRefused(error);
    } finally {
      setBusy(false);
      read(true);
    }
  };
  const end = (jobs: readonly JobListItem[]) =>
    send(async () => {
      // A computer that works on one is asked to end it. Those that wait end together, as they were seen.
      for (const job of jobs.filter((one) => !waits(one))) await change<Cancelled>('POST', `${ADDRESS}/${job.id}/cancel`, {});
      const waiting = jobs.filter(waits).map((job) => ({
        job_id: job.id,
        state: job.state,
        latest_run_id: job.latest_run_id,
        configuration_revision_id: job.configuration_revision_id,
      }));
      for (let from = 0; from < waiting.length; from += AT_ONCE) await change<Cancelled>('POST', `${ADDRESS}/cancel`, { jobs: waiting.slice(from, from + AT_ONCE) });
    });
  return {
    list: list?.key === key ? list : undefined,
    problem,
    refused,
    busy,
    read: () => read(true),
    more: () => {
      wanted.current.pages += 1;
      read(true);
    },
    end,
  };
}
