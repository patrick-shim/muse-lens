// Every collection, one line each: what runs and waits now, and what came of the earlier ones.
import { useState } from 'react';
import { Button, Dialog, Empty, Notice, Page, PageHead, Panel, Skeleton, Tag, ago, count, inEachLanguage, until, type Tone } from 'muselens-ui';
import type { JobListItem, QueueCancelBlocker } from '../../../generated/web-v1';
import { Link } from '../base/link';
import { address, go, type Place } from '../base/place';
import { NotRead, Refused } from '../base/reading';
import { SCREENS, viewOf } from '../frame/screens';
import { Views } from '../frame/views';
import { say } from '../words/say';
import { useCollections, waits, type Asked } from './data';
import { ProfileChoice } from './profile-choice';

const PATH = SCREENS.collections.path;
type Standing = { label: string; tone?: Tone | 'select' };
const STATES: Readonly<Record<string, Standing>> = inEachLanguage(() => ({
  queued: { label: say('Waiting') },
  paused: { label: say('Paused'), tone: 'warn' },
  leased: { label: say('Starts soon'), tone: 'select' },
  running: { label: say('Collecting'), tone: 'select' },
  processing: { label: say('Saving the rest'), tone: 'select' },
  succeeded: { label: say('Done'), tone: 'ok' },
  failed: { label: say('Failed'), tone: 'bad' },
  cancelled: { label: say('Ended early') },
}));
/** What the server says about a wait. It says it in English in every language. */
const REASONS: Readonly<Record<string, string>> = inEachLanguage(() => ({
  'Cancel requested. Waiting for the attempt to settle.': say('It is being ended.'),
  'Browser lease expired. Waiting for recovery.': say('The computer does not answer. Another one may take it over.'),
  'The profile is unavailable for server jobs.': say('The profile is off or was removed.'),
  'The pinned photo archive is disabled.': say('The place for its photos is turned off.'),
  'Waiting for the server to verify the photo archive again.': say('It waits until the NAS was checked.'),
  'Waiting for the next eligible start.': say('It waits for the time to start again.'),
  'Waiting for a browser client to claim this job.': say('It is in line for a computer.'),
  'Waiting for the browser client to start.': say('The computer is about to start.'),
  'Waiting for server processing to settle.': say('The server saves the last photos.'),
}));
const BLOCKERS: Readonly<Record<QueueCancelBlocker, string>> = inEachLanguage(() => ({
  browser_reserved: say('A computer is just taking it.'),
  awaiting_upload: say('Photos of it are on their way.'),
  unsettled_assets: say('Photos of it are being saved.'),
  unsettled_processing: say('Photos of it are being looked at.'),
  state_changed: say('It is being ended.'),
}));

/** Why it is not further and when it goes on, or what it left. */
function about(job: JobListItem) {
  const reason = job.wait_reason ? (REASONS[job.wait_reason] ?? job.wait_reason) : '';
  const again = job.retry_at ? say('Continues {time}.', { time: until(new Date(job.retry_at)) }) : '';
  const left = job.state === 'succeeded' && job.posts_left ? say('{count} post is left for the next turn.|{count} posts are left for the next turn.', { count: count(job.posts_left) }) : '';
  return [reason, again, left].filter(Boolean).join(' ');
}

function Row({ job, busy, onEnd }: { job: JobListItem; busy: boolean; onEnd: (jobs: JobListItem[]) => void }) {
  const state = STATES[job.state] ?? { label: job.state };
  const name = job.pinned_username;
  const held = waits(job) && !job.can_cancel && job.queue_cancel_blocker ? BLOCKERS[job.queue_cancel_blocker] : undefined;
  return (
    <li>
      <div>
        {name ? (
          <Link className="web-name" href={address(SCREENS.profiles.path, { profile: name })}>
            {name}
          </Link>
        ) : (
          <b>{say('A removed profile')}</b>
        )}
        <span className="sui-small sui-muted">{[about(job), held, say('Made {when}', { when: ago(new Date(job.created_at)) })].filter(Boolean).join(' ')}</span>
      </div>
      <span className="web-does">
        <Tag {...(state.tone && { tone: state.tone })}>{state.label}</Tag>
        {job.can_cancel && (
          <Button tone="quiet" disabled={busy} onClick={() => onEnd([job])} aria-label={say('End the collection of {name}', { name: name ?? '' })}>
            {waits(job) ? say('Take out') : say('End')}
          </Button>
        )}
      </span>
    </li>
  );
}

function Ending({ jobs, busy, onClose, onSure }: { jobs: readonly JobListItem[] | undefined; busy: boolean; onClose: () => void; onSure: () => void }) {
  const one = jobs?.length === 1 ? jobs[0] : undefined;
  const runs = one && !waits(one);
  return (
    <Dialog
      open={jobs !== undefined}
      title={one ? say('End the collection of {name}?', { name: one.pinned_username ?? '' }) : say('Take {count} collection out of the line?|Take {count} collections out of the line?', { count: count(jobs?.length ?? 0) })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{say('Leave it')}</Button>
          <Button tone="primary" disabled={busy} onClick={onSure}>
            {runs ? say('End') : say('Take out')}
          </Button>
        </>
      }
    >
      <p>
        {runs
          ? say('The computer saves the photos it has already received, and then stops working on this profile.')
          : say('Nothing is lost. Saved photos stay, and the next collection finds the posts that are missing.')}
      </p>
    </Dialog>
  );
}

function Panels({ asked, jobs, busy, onEnd }: { asked: Asked; jobs: readonly JobListItem[]; busy: boolean; onEnd: (jobs: JobListItem[]) => void }) {
  const list = (label: string, some: readonly JobListItem[]) => (
    <ul className="web-list" aria-label={label}>
      {some.map((job) => (
        <Row key={job.id} job={job} busy={busy} onEnd={onEnd} />
      ))}
    </ul>
  );
  if (asked.view === 'history') return <Panel>{list(say('Earlier collections'), jobs)}</Panel>;
  const line = jobs.filter(waits);
  const running = jobs.filter((job) => !waits(job));
  const free = line.filter((job) => job.can_cancel);
  return (
    <>
      {running.length > 0 && <Panel title={say('Under way')}>{list(say('Under way'), running)}</Panel>}
      {line.length > 0 && (
        <Panel
          title={say('In line')}
          action={
            free.length > 1 && (
              <Button tone="quiet" disabled={busy} onClick={() => onEnd(free)}>
                {say('Take all {count} out', { count: count(free.length) })}
              </Button>
            )
          }
        >
          {list(say('In line'), line)}
        </Panel>
      )}
    </>
  );
}

export function CollectionsScreen({ place, moved }: { place: Place; moved: string }) {
  const asked: Asked = { view: viewOf('collections', place.query), profile: place.query.get('profile') ?? undefined };
  const { list, problem, refused, busy, read, more, end } = useCollections(asked, moved);
  const [ending, setEnding] = useState<JobListItem[]>();
  return (
    <Page>
      <PageHead title={SCREENS.collections.label} lead={say('A collection gets the new photos of one profile. A computer takes the next one in line by itself.')}>
        <ProfileChoice chosen={asked.profile} onPick={(profile) => go(address(PATH, { view: asked.view, profile }))} />
      </PageHead>
      <Views of="collections" current={asked.view} />
      <NotRead problem={problem} again={read} />
      <Refused problem={refused} />
      {!list && !problem && <Skeleton height={240} />}
      {list && asked.view === 'now' && list.left.length > 0 && !asked.profile && (
        <Notice icon="list-checks" title={say('{count} profile was not put in line again|{count} profiles were not put in line again', { count: count(list.left.length) })}>
          {say('An earlier collection of them had not ended yet: {names}', { names: list.left.join(', ') })}
        </Notice>
      )}
      {list && list.jobs.length > 0 && <Panels asked={asked} jobs={list.jobs} busy={busy} onEnd={setEnding} />}
      {list?.jobs.length === 0 && (
        <Empty icon="list-checks" title={asked.view === 'now' ? say('Nothing runs or waits') : say('No collection has ended yet')}>
          <p>{asked.view === 'now' ? say('Start a collection in the app of a computer.') : say('What was collected is listed here.')}</p>
        </Empty>
      )}
      {list?.older && (
        <Button className="web-more" onClick={more}>
          {say('Show earlier ones')}
        </Button>
      )}
      <Ending
        jobs={ending}
        busy={busy}
        onClose={() => setEnding(undefined)}
        onSure={() => {
          if (ending) void end(ending);
          setEnding(undefined);
        }}
      />
    </Page>
  );
}
