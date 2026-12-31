import { useState } from 'react';
import {
  Button,
  Empty,
  HealthPanel,
  Notice,
  Page,
  PageHead,
  plainName,
  Panel,
  ProblemNotice,
  ProblemPanel,
  ProgressBar,
  STAND_TONES,
  Skeleton,
  Stat,
  Status,
  Tag,
  ago,
  count,
  paceWait,
  until,
  waiting,
  type WaitReason,
} from 'muselens-ui';
import type {
  Computer,
  Progress,
  RunningJob,
  WaitingJob,
} from '../../../generated/web-v1';
import { GoButton, Link } from '../base/link';
import { address } from '../base/place';
import { leadsTo, SCREENS } from '../frame/screens';
import { say } from '../words/say';

/** Reasons the owner should see above everything else, in this order. */
const HELD: WaitReason[] = [
  'restricted',
  'signed_out',
  'archive_unavailable',
  'rate_limited',
  'computer_not_answering',
];

const when = (job: WaitingJob) => (job.until ? new Date(job.until) : undefined);

function Held({ jobs, now }: { jobs: readonly WaitingJob[]; now: Date }) {
  return HELD.map((reason) => {
    const held = jobs.filter((job) => job.reason === reason);
    const first = held[0];
    if (!first) return null;
    const words = waiting(reason, when(first), now);
    const who = held.length === 1 ? first.username : say('{name} and {count} more', { name: first.username, count: count(held.length - 1) });
    return (
      <Notice
        key={reason}
        tone={words.tone}
        title={words.title}
        {...(words.tone === 'bad' ? {} : { icon: 'clock' as const })}
      >
        {words.doing} {words.youCan} <span className="sui-muted">({who})</span>
      </Notice>
    );
  });
}

const paceOf = (computer: Computer | undefined, now: Date) => {
  const wait = computer?.waiting;
  if (!wait) return undefined;
  const when = wait.until ? new Date(wait.until) : undefined;
  return {
    reason: wait.reason,
    words: paceWait(wait.reason, when, now, wait.limit),
    again: when ? say('Continues {when}', { when: until(when, now) }) : say('Continues when you press Resume'),
  };
};

/** Instagram slowing the account down is the owner's business; the usual rests are not. */
function PaceHeld({ computers, now }: { computers: readonly Computer[]; now: Date }) {
  // One notice for each reason and time: two logins may go on at different times.
  const groups = new Map<string, Computer[]>();
  for (const reason of ['stopped', 'slow_down'] as const) {
    for (const computer of computers) {
      if (computer.waiting?.reason !== reason) continue;
      const key = `${reason} ${computer.waiting.until ?? ''}`;
      groups.set(key, [...(groups.get(key) ?? []), computer]);
    }
  }
  return [...groups].map(([key, held]) => {
    const { words } = paceOf(held[0], now)!;
    return (
      <ProblemNotice key={key} words={words}>
        <span className="sui-muted">({held.map((computer) => computer.name).join(', ')})</span>
      </ProblemNotice>
    );
  });
}

function Running({ job, computer, now }: { job: RunningJob; computer?: Computer; now: Date }) {
  const known = job.post != null && job.posts != null;
  const pace = paceOf(computer, now);
  return (
    <Panel
      title={<Link href={address(SCREENS.profiles.path, { profile: job.username })}>{job.username}</Link>}
      action={pace ? <Status tone="warn">{say('Resting')}</Status> : <Status>{say('Collecting')}</Status>}
    >
      <p className="sui-small sui-muted">
        {[job.computer && plainName(job.computer), say('Started {when}', { when: ago(new Date(job.started_at), now) })].filter(Boolean).join(' · ')}
      </p>
      <p className="web-step">
        {known ? (
          <>
            <b>
              {count(job.post!)} / {count(job.posts!)}
            </b>{' '}
            {say('posts')}
          </>
        ) : (
          say('Looking through the posts')
        )}
      </p>
      <ProgressBar
        still={!!pace}
        label={say('Progress of {name}', { name: job.username })}
        {...(known ? { value: job.post!, max: job.posts! } : {})}
      />
      {pace && (
        <p className="sui-small sui-muted web-pace">
          {pace.words.title} · {pace.again}
        </p>
      )}
      <div className="web-counts">
        <Stat value={count(job.photos_saved)} label={say('Saved')} />
        {job.photos_there != null && <Stat value={count(job.photos_there)} label={say('There already')} />}
        <Stat value={count(job.photos_left)} label={say('Left')} />
        <Stat value={count(job.photos_without_person)} label={say('No person')} />
        <Stat value={count(job.photos_failed)} label={say('Failed')} />
      </div>
    </Panel>
  );
}

function Waiting({ job, now }: { job: WaitingJob; now: Date }) {
  const words = waiting(job.reason, when(job), now);
  return (
    <li>
      <div>
        <b>{job.username}</b>
        {job.computer && <span className="sui-small sui-muted">{plainName(job.computer)}</span>}
      </div>
      <Tag {...(words.tone === 'ok' ? {} : { tone: words.tone })}>{words.label}</Tag>
    </li>
  );
}

/** Its own words know more than the records, as that it needs a login or was paused. */
function standing({ online, said, waiting }: Computer, busy: boolean): { tone: 'ok' | 'warn' | 'off'; words: string } {
  if (said) return { tone: STAND_TONES[said.stands] ?? 'off', words: said.words };
  if (!online) return { tone: 'off', words: say('Off') };
  if (waiting) return { tone: 'warn', words: say('Resting') };
  return { tone: 'ok', words: busy ? say('Collecting') : say('On') };
}

function Computers({ computers, running, now, atHome }: { computers: readonly Computer[]; running: readonly RunningJob[]; now: Date; atHome: boolean }) {
  const busy = new Set(running.map((job) => job.computer));
  return (
    <Panel title={say('Computers')} action={atHome && <Link href={leadsTo('computers')}>{say('Manage')}</Link>}>
      {computers.length === 0 ? (
        <Empty icon="laptop" title={say('No computer is connected')}>
          {atHome && <GoButton href={leadsTo('computers')}>{say('Connect a computer')}</GoButton>}
        </Empty>
      ) : (
        <ul className="web-list" aria-label={say('Computers')}>
          {computers.map((computer, index) => (
            <li key={index}>
              <div>
                <b>{plainName(computer.name)}</b>
                {paceOf(computer, now) && (
                  <span className="sui-small web-pace">
                    {paceOf(computer, now)!.words.title} · {paceOf(computer, now)!.again}
                  </span>
                )}
                <span className="sui-small sui-muted">
                  {running
                    .filter((job) => job.computer === computer.name)
                    .map((job) => job.username)
                    .join(', ') ||
                    (computer.online
                      ? say('Nothing to do right now')
                      : computer.last_seen
                        ? say('Last seen {when}', { when: ago(new Date(computer.last_seen), now) })
                        : say('Not seen yet'))}
                  {computer.version && ` · ${say('App {version}', { version: computer.version })}`}
                </span>
              </div>
              <Status tone={standing(computer, busy.has(computer.name)).tone}>{standing(computer, busy.has(computer.name)).words}</Status>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

/** So many are seen at once, the ones with a reason of their own first, as the server sends them. */
const FIRST = 8;

function Queue({ jobs, total, now, atHome }: { jobs: readonly WaitingJob[]; total: number; now: Date; atHome: boolean }) {
  const [all, setAll] = useState(false);
  const shown = all ? jobs : jobs.slice(0, FIRST);
  const hidden = jobs.length - shown.length;
  return (
    <Panel title={total ? say('Waiting: {count}', { count: count(total) }) : say('Waiting')} action={atHome && total > 0 && <Link href={leadsTo('collections')}>{say('Manage')}</Link>}>
      {jobs.length === 0 ? (
        <p className="sui-muted">{say('Nothing is waiting.')}</p>
      ) : (
        <ul className="web-list" aria-label={say('Waiting')}>
          {shown.map((job) => (
            <Waiting key={job.job_id} job={job} now={now} />
          ))}
        </ul>
      )}
      {hidden > 0 && <Button onClick={() => setAll(true)}>{say('Show {count} more', { count: count(hidden) })}</Button>}
      {total > jobs.length && <p className="sui-small sui-muted">{say('And {count} more.', { count: count(total - jobs.length) })}</p>}
    </Panel>
  );
}

export function ProgressScreen({
  progress,
  atHome,
  now,
}: {
  progress: Progress | undefined;
  /** The other screens open at home only. */
  atHome: boolean;
  now: Date;
}) {
  if (!progress)
    return (
      <Page>
        <PageHead title={SCREENS.progress.label} />
        <Skeleton height={140} />
        <Skeleton />
      </Page>
    );
  const { running, computers, today, problems } = progress;
  const queue = progress.waiting;
  const busy = new Set(running.map((job) => job.computer));
  const collecting = [...busy].filter(
    (name) => !computers.some((computer) => computer.name === name && computer.waiting),
  ).length;
  const lead = running.length
    ? collecting
      ? say('{count} computer is collecting.|{count} computers are collecting.', { count: collecting })
      : say('The computers rest for a while.')
    : progress.waiting_total
      ? say('No computer is collecting. {count} waiting.', { count: count(progress.waiting_total) })
      : say('Nothing to do right now.');
  return (
    <Page>
      <PageHead title={SCREENS.progress.label} lead={lead} />
      <HealthPanel parts={progress.health ?? []} now={now} />
      <PaceHeld computers={computers} now={now} />
      <Held jobs={queue} now={now} />
      {running.length > 0 && (
        <div className="sui-columns">
          {running.map((job) => (
            <Running
              key={job.job_id}
              job={job}
              now={now}
              {...(computers.find((c) => c.name === job.computer)
                ? { computer: computers.find((c) => c.name === job.computer)! }
                : {})}
            />
          ))}
        </div>
      )}
      <Panel title={say('Today')}>
        <div className="sui-stats">
          <Stat value={count(today.photos_saved)} label={say('Photos saved')} />
          <Stat value={count(today.profiles_finished)} label={say('Profiles done')} />
          <Stat value={count(today.photos_without_person)} label={say('Photos without a person')} />
          <Stat value={count(today.photos_failed)} label={say('Photos that failed')} />
        </div>
      </Panel>
      <ProblemPanel problems={problems} now={now} />
      <div className="web-halves">
        <Queue jobs={queue} total={progress.waiting_total} now={now} atHome={atHome} />
        <Computers computers={computers} running={running} now={now} atHome={atHome} />
      </div>
    </Page>
  );
}
