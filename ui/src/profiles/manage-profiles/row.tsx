// One profile in the list: what it does now, its switch and its priority.
import type { ReactNode } from 'react';
import type { Profile, ProfilePriority, RunningJob } from '../../../../server/generated/web-v1';
import { Button, Select } from '../../parts/controls';
import { ProgressBar, Tag } from '../../parts/display';
import { plainName } from '../../words/computer-names';
import { count } from '../../words/format';
import { Icon } from '../../base/icons';
import { ProfileRow } from '../profiles';
import { waiting } from '../../words/words';
import type { ProfileChanges } from './changes';
import { about, labelOf, PRIORITIES } from './words';

/** What a computer does with a profile now. An older server only names the computer. */
type Collecting = { computer?: string | null; photos_saved: number; post?: number | null; posts?: number | null };
function collecting({ work }: Profile): Collecting | undefined {
  return work && !work.waiting && work.photos_saved != null ? { ...work, photos_saved: work.photos_saved } : undefined;
}
const postsDone = ({ post, posts }: Collecting) => (post != null && posts != null ? { value: post, max: posts } : undefined);

function RowState({ profile, job: told, now }: { profile: Profile; job?: RunningJob; now: Date }) {
  const job: Collecting | undefined = told ?? collecting(profile);
  const posts = job && postsDone(job);
  if (profile.state === 'archived') return null;
  if (job)
    return (
      <>
        <b>{job.computer ? `${plainName(job.computer)}에서 수집 중` : '수집 중'}</b>
        <div className="sui-small sui-muted">
          {posts && `포스트 ${count(posts.max)}개 중 ${count(posts.value)}개, `}저장 {count(job.photos_saved)}장
        </div>
        <ProgressBar label={`${profile.username} 진행`} {...posts} />
      </>
    );
  const work = profile.work;
  if (work?.waiting && work.waiting !== 'profile_off') {
    const words = waiting(work.waiting, work.until ? new Date(work.until) : undefined, now);
    return <Tag {...(words.tone === 'ok' ? {} : { tone: words.tone })}>{words.label}</Tag>;
  }
  if (profile.state === 'paused') return null;
  if (work && !work.waiting)
    return <Tag tone="select">{work.computer ? `${plainName(work.computer)}에서 수집 중` : '수집 중'}</Tag>;
  return null;
}
/** The priority of a profile, changed without opening it. */
function PriorityPick({
  profile,
  disabled,
  onChange,
}: {
  profile: Profile;
  disabled: boolean;
  onChange: (priority: ProfilePriority) => void;
}) {
  return (
    <span className="manage-priority" data-priority={profile.priority}>
      <Select hideLabel label={`${profile.username} 우선순위`} options={PRIORITIES} value={profile.priority} disabled={disabled} onChange={onChange} />
      <Icon name="chevron-down" />
    </span>
  );
}

/** Several profiles are being chosen, by their names. */
export type Choosing = { names: readonly string[]; /** No more can be chosen. */ full: boolean; onToggle: (name: string) => void; /** Where one is that cannot be chosen. */ elsewhere?: (name: string) => string | undefined; /** Chooses it all the same, away from there. */ onMove?: (name: string) => void };

export function ManagedRow({
  profile,
  job,
  picture,
  extra,
  held,
  choosing,
  changes,
  now,
  onOpen,
}: {
  profile: Profile;
  job: RunningJob | undefined;
  picture: string | undefined;
  extra?: ReactNode;
  held?: ReactNode;
  choosing?: Choosing | undefined;
  changes: ProfileChanges;
  now: Date;
  onOpen: () => void;
}) {
  const archived = profile.state === 'archived';
  const busy = changes.busy.has(profile.id);
  // Empty when there is nothing to tell, so the row stays low.
  const state = (
    <>
      {held}
      <RowState profile={profile} now={now} {...(job ? { job } : {})} />
    </>
  );
  if (choosing) {
    const chosen = choosing.names.includes(profile.username);
    const on = profile.state === 'on';
    const elsewhere = on && !chosen ? choosing.elsewhere?.(profile.username) : undefined;
    const { onMove } = choosing;
    return (
      <ProfileRow
        name={labelOf(profile)}
        {...(picture ? { avatar: picture } : {})}
        detail={elsewhere ? `${elsewhere}에 있어 고를 수 없습니다` : on ? about(profile, now) : '꺼 둔 프로필입니다. 켜면 고를 수 있습니다'}
        enabled={on && !elsewhere}
        selected={chosen}
        choosing={{ chosen, disabled: !on || elsewhere !== undefined || (choosing.full && !chosen) }}
        onOpen={() => choosing.onToggle(profile.username)}
        state={state}
        end={
          chosen ? (
            <Icon name="check" />
          ) : (
            elsewhere &&
            onMove && (
              <Button aria-label={`${profile.username} 이 묶음으로 옮기기`} disabled={choosing.full} onClick={() => onMove(profile.username)}>
                이 묶음으로 옮기기
              </Button>
            )
          )
        }
      />
    );
  }
  return (
    <ProfileRow
      name={labelOf(profile)}
      {...(picture ? { avatar: picture } : {})}
      detail={about(profile, now)}
      enabled={profile.state === 'on'}
      {...(archived ? {} : { onEnabled: (on: boolean) => changes.turn(profile, on) })}
      onOpen={onOpen}
      state={state}
      end={
        archived ? (
          <Button
            icon="rotate-ccw"
            aria-label={`${profile.username} 다시 넣기`}
            disabled={busy}
            onClick={() => changes.restore(profile)}
          >
            다시 넣기
          </Button>
        ) : (
          <>
            {extra}
            <PriorityPick profile={profile} disabled={busy} onChange={(priority) => changes.prioritize(profile, priority)} />
          </>
        )
      }
    />
  );
}
