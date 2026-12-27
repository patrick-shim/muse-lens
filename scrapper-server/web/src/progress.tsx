import {
  Empty,
  Notice,
  Page,
  PageHead,
  Panel,
  ProgressBar,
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
} from 'scrapper-ui';
import type {
  Computer,
  Problem,
  Progress,
  RunningJob,
  ServerUpdate,
  WaitingJob,
} from '../../generated/web-v1';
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
    words: paceWait(wait.reason, when, now),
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
      <Notice key={key} tone={words.tone} title={words.title}>
        {words.doing} {words.youCan}{' '}
        <span className="sui-muted">({held.map((computer) => computer.name).join(', ')})</span>
      </Notice>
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
        {job.computer} · {ago(new Date(job.started_at), now)} 시작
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

function problemText(problem: Problem) {
  if (problem.kind === 'archive')
    return { title: 'NAS 저장소를 확인할 수 없습니다', text: `${count(problem.count)}곳에 문제가 있습니다.` };
  if (problem.kind === 'failed_job')
    return {
      title: `${problem.username ?? ''} 수집이 실패했습니다`,
      text: `최근 7일에 ${count(problem.count)}번. 다음 수집이 성공하면 사라집니다.`,
    };
  return {
    title: `${problem.username ?? ''} 사진을 저장하지 못했습니다`,
    text: `최근 7일에 ${count(problem.count)}장.`,
  };
}

function Waiting({ job, now }: { job: WaitingJob; now: Date }) {
  const words = waiting(job.reason, when(job), now);
  return (
    <li>
      <div>
        <b>{job.username}</b>
        {job.computer && <span className="sui-small sui-muted">{job.computer}</span>}
      </div>
      <Tag {...(words.tone === 'ok' ? {} : { tone: words.tone })}>{words.label}</Tag>
    </li>
  );
}

export function ProgressScreen({
  progress,
  update,
  now,
}: {
  progress: Progress | undefined;
  update: ServerUpdate | undefined;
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
  const more = progress.waiting_total - queue.length;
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
      {problems.length > 0 && (
        <Panel title={`문제 ${count(problems.length)}건`}>
          <ul className="web-list" aria-label="문제">
            {problems.map((problem, index) => {
              const { title, text } = problemText(problem);
              return (
                <li key={index}>
                  <div>
                    <b>{title}</b>
                    <span className="sui-small sui-muted">{text}</span>
                  </div>
                  {problem.at && <span className="sui-small sui-muted">{ago(new Date(problem.at), now)}</span>}
                </li>
              );
            })}
          </ul>
        </Panel>
      )}
      <div className="sui-columns">
        <Panel title={`기다림 ${count(progress.waiting_total)}`}>
          {queue.length === 0 ? (
            <p className="sui-muted">기다리는 일이 없습니다.</p>
          ) : (
            <ul className="web-list" aria-label="기다리는 일">
              {queue.map((job) => (
                <Waiting key={job.job_id} job={job} now={now} />
              ))}
            </ul>
          )}
          {more > 0 && <p className="sui-small sui-muted">그 밖에 {count(more)}개가 더 있습니다.</p>}
        </Panel>
        <Panel title="컴퓨터">
          {computers.length === 0 ? (
            <Empty icon="laptop" title="연결된 컴퓨터가 없습니다" />
          ) : (
            <ul className="web-list" aria-label="컴퓨터">
              {computers.map((computer, index) => (
                <li key={index}>
                  <div>
                    <b>{computer.name}</b>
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
                    </span>
                  </div>
                  <Status tone={!computer.online ? 'off' : computer.waiting ? 'warn' : 'ok'}>
                    {!computer.online
                      ? '연결 없음'
                      : computer.waiting
                        ? '쉬는 중'
                        : busy.has(computer.name)
                          ? '수집 중'
                          : '연결됨'}
                  </Status>
                </li>
              ))}
            </ul>
          )}
        </Panel>
      </div>
      {update && <VersionPanel update={update} now={now} />}
      <p className="web-old sui-small">
        <a href="/">이전 관리 화면</a>
      </p>
    </Page>
  );
}
