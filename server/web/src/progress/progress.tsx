import { useState, type ReactNode } from 'react';
import {
  Button,
  ButtonLink,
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
  ServerUpdate,
  WaitingJob,
} from '../../../generated/web-v1';
import { VersionPanel } from './update';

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
    const who = held.length === 1 ? first.username : `${first.username} 외 ${count(held.length - 1)}개`;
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
    again: when ? `${until(when, now)}에 다시 시작` : '직접 눌러야 다시 시작',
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
      title={job.username}
      action={pace ? <Status tone="warn">쉬는 중</Status> : <Status>수집 중</Status>}
    >
      <p className="sui-small sui-muted">
        {job.computer && plainName(job.computer)} · {ago(new Date(job.started_at), now)} 시작
      </p>
      <p className="web-step">
        {known ? (
          <>
            <b>
              {count(job.post!)} / {count(job.posts!)}
            </b>{' '}
            포스트
          </>
        ) : (
          '포스트를 살펴보는 중'
        )}
      </p>
      <ProgressBar
        still={!!pace}
        label={`${job.username} 진행`}
        {...(known ? { value: job.post!, max: job.posts! } : {})}
      />
      {pace && (
        <p className="sui-small sui-muted web-pace">
          {pace.words.title} · {pace.again}
        </p>
      )}
      <div className="web-counts">
        <Stat value={count(job.photos_saved)} label="저장" />
        <Stat value={count(job.photos_left)} label="남음" />
        <Stat value={count(job.photos_without_person)} label="사람 없음" />
        <Stat value={count(job.photos_failed)} label="실패" />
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
  if (!online) return { tone: 'off', words: '꺼짐' };
  if (waiting) return { tone: 'warn', words: '쉬는 중' };
  return { tone: 'ok', words: busy ? '수집 중' : '켜져 있음' };
}

function Computers({ computers, running, now, atHome }: { computers: readonly Computer[]; running: readonly RunningJob[]; now: Date; atHome: boolean }) {
  const busy = new Set(running.map((job) => job.computer));
  return (
    <Panel title="컴퓨터">
      {computers.length === 0 ? (
        <Empty icon="laptop" title="연결된 컴퓨터가 없습니다">
          {atHome && <ButtonLink href="/app/computers">컴퓨터 연결하기</ButtonLink>}
        </Empty>
      ) : (
        <ul className="web-list" aria-label="컴퓨터">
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
                      ? '지금 하는 일이 없습니다'
                      : computer.last_seen
                        ? `마지막 연결 ${ago(new Date(computer.last_seen), now)}`
                        : '아직 연결한 적 없음')}
                  {computer.version && ` · 클라이언트 ${computer.version}`}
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

function Queue({ jobs, total, now }: { jobs: readonly WaitingJob[]; total: number; now: Date }) {
  const [all, setAll] = useState(false);
  const shown = all ? jobs : jobs.slice(0, FIRST);
  const hidden = jobs.length - shown.length;
  return (
    <Panel title={`기다림 ${count(total)}`}>
      {jobs.length === 0 ? (
        <p className="sui-muted">기다리는 일이 없습니다.</p>
      ) : (
        <ul className="web-list" aria-label="기다리는 일">
          {shown.map((job) => (
            <Waiting key={job.job_id} job={job} now={now} />
          ))}
        </ul>
      )}
      {hidden > 0 && <Button onClick={() => setAll(true)}>{count(hidden)}개 더 보기</Button>}
      {total > jobs.length && <p className="sui-small sui-muted">그 밖에 {count(total - jobs.length)}개가 더 있습니다.</p>}
    </Panel>
  );
}

export function ProgressScreen({
  progress,
  update,
  maintenance,
  phones,
  atHome,
  now,
}: {
  progress: Progress | undefined;
  update: ServerUpdate | undefined;
  /** The panel that stops all work. */
  maintenance: ReactNode;
  phones: ReactNode;
  /** The old screens open at home only. */
  atHome: boolean;
  now: Date;
}) {
  if (!progress)
    return (
      <Page>
        <PageHead title="진행 상황" />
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
      ? `컴퓨터 ${count(collecting)}대가 수집하고 있습니다.`
      : '수집하던 컴퓨터가 잠시 쉬고 있습니다.'
    : progress.waiting_total
      ? `지금 수집하는 컴퓨터가 없습니다. ${count(progress.waiting_total)}개가 기다립니다.`
      : '지금 하는 일이 없습니다.';
  return (
    <Page>
      <PageHead title="진행 상황" lead={lead} />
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
      <Panel title="오늘">
        <div className="sui-stats">
          <Stat value={count(today.photos_saved)} label="저장한 사진" />
          <Stat value={count(today.profiles_finished)} label="마친 프로필" />
          <Stat value={count(today.photos_without_person)} label="사람 없는 사진" />
          <Stat value={count(today.photos_failed)} label="실패한 사진" />
        </div>
      </Panel>
      <ProblemPanel problems={problems} now={now} />
      <div className="web-halves">
        <Queue jobs={queue} total={progress.waiting_total} now={now} />
        <div>
          <Computers computers={computers} running={running} now={now} atHome={atHome} />
          {maintenance}
          {phones}
          {update && <VersionPanel update={update} now={now} />}
        </div>
      </div>
      {atHome && (
        <p className="web-old sui-small">
          <a href="/">이전 관리 화면</a>
        </p>
      )}
    </Page>
  );
}
