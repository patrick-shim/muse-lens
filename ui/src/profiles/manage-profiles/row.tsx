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
import { say } from '../../words/say';

/** What a computer does with a profile now. An older server only names the computer. */
type Collecting = { computer?: string | null; photos_saved: number; post?: number | null; posts?: number | null };
function collecting({ work }: Profile): Collecting | undefined {
  return work && !work.waiting && work.photos_saved != null ? { ...work, photos_saved: work.photos_saved } : undefined;
}
const postsDone = ({ post, posts }: Collecting) => (post != null && posts != null ? { value: post, max: posts } : undefined);

const atWork = (computer?: string | null) => (computer ? say('Collecting on {computer}', { computer: plainName(computer) }) : say('Collecting'));

function RowState({ profile, job: told, now }: { profile: Profile; job?: RunningJob; now: Date }) {
  const job: Collecting | undefined = told ?? collecting(profile);
  const posts = job && postsDone(job);
  if (profile.state === 'archived') return null;
  if (job)
    return (
      <>
        <b>{atWork(job.computer)}</b>
        <div className="sui-small sui-muted">
          {posts && `${say('{done} of {all} posts', { done: count(posts.value), all: count(posts.max) })}, `}
          {say('{count} photo saved|{count} photos saved', { count: count(job.photos_saved) })}
        </div>
        <ProgressBar label={say('Progress of {name}', { name: profile.username })} {...posts} />
      </>
    );
  const work = profile.work;
  if (work?.waiting && work.waiting !== 'profile_off') {
    const words = waiting(work.waiting, work.until ? new Date(work.until) : undefined, now);
    return <Tag {...(words.tone === 'ok' ? {} : { tone: words.tone })}>{words.label}</Tag>;
  }
  if (profile.state === 'paused') return null;
  if (work && !work.waiting)
    return <Tag tone="select">{atWork(work.computer)}</Tag>;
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
      <Select hideLabel label={say('Priority of {name}', { name: profile.username })} options={PRIORITIES} value={profile.priority} disabled={disabled} onChange={onChange} />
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
        detail={elsewhere ? say('Cannot be chosen, as it is in {elsewhere}', { elsewhere }) : on ? about(profile, now) : say('This profile is off. Turn it on to choose it')}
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
              <Button aria-label={say('Move {name} to this set', { name: profile.username })} disabled={choosing.full} onClick={() => onMove(profile.username)}>
                {say('Move to this set')}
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
            aria-label={say('Put {name} back', { name: profile.username })}
            disabled={busy}
            onClick={() => changes.restore(profile)}
          >
            {say('Put back')}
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
