// The posts of one profile that are not on the NAS with all of their photos, and the request
// to open them once more. Without any there is nothing to see.
import { useEffect, useRef, useState } from 'react';
import type { SkippedPage, SkippedPost } from '../../../../server/generated/web-v1';
import { Button } from '../../parts/controls';
import { count, date } from '../../words/format';
import type { Problem, ProfileRequests } from '../requests';
import { isProblem } from '../requests';
import { nextTry, requestProblem, skipped } from '../../words/words';

/** Only what does not come again by itself is worth a request. */
const canBeAsked = ({ next }: SkippedPost) => next === 'later' || next === 'on_request';
const why = ({ missing_photos, reason }: SkippedPost) =>
  missing_photos > 0 ? `사진 ${count(missing_photos)}장이 NAS에 없습니다` : skipped(reason ?? '');

export function Skipped({ profile, requests }: { profile: number; requests: ProfileRequests }) {
  const [list, setList] = useState<SkippedPage>();
  const [problem, setProblem] = useState<Problem>();
  const [busy, setBusy] = useState(false);
  const open = useRef(true);
  const run = async (work: () => Promise<SkippedPage>) => {
    setBusy(true);
    try {
      const page = await work();
      if (!open.current) return;
      setList(page);
      setProblem(undefined);
    } catch (error) {
      if (!isProblem(error)) throw error;
      if (open.current) setProblem(error);
    } finally {
      if (open.current) setBusy(false);
    }
  };
  useEffect(() => {
    open.current = true;
    void run(() => requests.skipped(profile));
    return () => void (open.current = false);
  }, [profile]);
  const again = (posts: string[]) =>
    void run(async () => {
      await requests.change('POST', `/${profile}/skipped/retry`, { posts });
      return requests.skipped(profile);
    });
  const more = () =>
    void run(async () => {
      const page = await requests.skipped(profile, list!.next_cursor!);
      return { ...page, posts: [...list!.posts, ...page.posts] };
    });

  if (!problem && !list?.total) return null;
  return (
    <section className="manage-skipped" aria-label="건너뛴 포스트" aria-busy={busy}>
      <div>
        <h3>건너뛴 포스트{list ? ` ${count(list.total)}개` : ''}</h3>
        {(list?.posts.some(canBeAsked) || list?.next_cursor) && (
          <Button icon="rotate-ccw" disabled={busy} onClick={() => again([])}>
            모두 다시 받기
          </Button>
        )}
      </div>
      {problem && <p role="alert">{requestProblem(problem.code).title}</p>}
      {list && (
        <ul>
          {list.posts.map((post) => (
            <li key={post.post}>
              <div>
                <b>{post.published_at ? date(new Date(post.published_at)) : post.post}</b>
                <span>{why(post)}</span>
                <span>{nextTry(post.next)}</span>
              </div>
              {canBeAsked(post) && (
                <Button tone="quiet" disabled={busy} aria-label={`${post.post} 다시 받기`} onClick={() => again([post.post])}>
                  다시 받기
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
      {list?.next_cursor && (
        <Button disabled={busy} onClick={more}>
          더 보기 ({count(list.posts.length)} / {count(list.total)})
        </Button>
      )}
    </section>
  );
}
