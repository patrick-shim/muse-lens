// The check of the whole NAS: what goes on, what the last one found, when it runs by itself, and
// the question about files that are gone. It changes records only, never a file.
import { useEffect, useState, type ReactNode } from 'react';
import {
  Button,
  ButtonLink,
  Dialog,
  Icon,
  Notice,
  Panel,
  ProgressBar,
  Segmented,
  SettingRow,
  Skeleton,
  Stat,
  Status,
  Switch,
  Tag,
  TextField,
  ago,
  count,
  requestProblem,
  until,
  zoneName,
} from 'muselens-ui';
import type {
  ArchiveCheck,
  CheckKind,
  CheckQuestion,
  CheckReport,
  EndedCheck,
  FileChangeKind,
  FileProblemKind,
  RunningCheck,
} from '../../../generated/web-v1';
import { NotRead, Refused } from '../base/reading';
import { useArchiveCheck, type Plan, type Send } from './check';

const STEPS: Record<RunningCheck['step'], string> = {
  waiting: '곧 시작합니다',
  listing: '파일 목록을 읽고 있습니다',
  reading: '새로 생기거나 바뀐 사진을 읽고 있습니다',
  writing: '앱의 기록을 맞추고 있습니다',
  rereading: '모든 사진을 다시 읽고 있습니다',
};
const KINDS: Record<CheckKind, string> = { quick: '빠른 확인', full: '모든 사진 확인', preview: '미리 보기' };
const CHANGES: Record<FileChangeKind, string> = {
  added: '추가',
  moved: '옮김',
  edited: '바뀜',
  missing: '없어짐',
  unseen: '안 보임',
};
const PROBLEMS: Record<FileProblemKind, { title: string; todo: string }> = {
  damaged: { title: '내용이 저장한 때와 다릅니다', todo: '백업에 있으면 그 파일로 바꿔 주세요. 없으면 지워 주세요. 다음 수집 때 다시 받습니다.' },
  unusable: { title: '사진으로 열리지 않습니다', todo: '열어 보고, 필요 없으면 NAS에서 지워 주세요.' },
  name_collision: { title: '이름이 거의 같은 파일이 또 있습니다', todo: 'Mac과 Windows가 둘을 구별하지 못합니다. 하나의 이름을 바꿔 주세요.' },
  name_in_use: { title: '없어진 사진이 쓰던 이름입니다', todo: '없어진 사진에 답하면 다음 확인에서 풀립니다.' },
  folder_not_readable: { title: '폴더를 읽지 못했습니다', todo: 'NAS에서 이 폴더의 권한을 확인해 주세요.' },
};

function Question({ question, busy, send }: { question: CheckQuestion; busy: boolean; send: Send }) {
  // The list that is read is the list that is answered, also when the check finds more meanwhile.
  const [read, setRead] = useState<CheckQuestion>();
  const answer = (yes: boolean) => {
    if (read) void send('answer', { until: read.until, yes });
    setRead(undefined);
  };
  const files = `사진 ${count(question.files)}장`;
  return (
    <>
      <Notice
        tone="warn"
        title={question.declined ? `${files}이 아직 제자리에 없습니다` : `${files}이 사라졌습니다. 직접 지우셨나요?`}
        actions={
          <Button tone={question.declined ? 'plain' : 'primary'} onClick={() => setRead(question)}>
            {question.declined ? '다시 답하기' : '목록 보고 답하기'}
          </Button>
        }
      >
        {question.declined
          ? '지우지 않았다고 답하셔서 기록을 그대로 두었습니다. 사진이 돌아오면 저절로 풀립니다.'
          : '한꺼번에 많이 사라져서 먼저 여쭙니다. 답하실 때까지 기록을 그대로 둡니다.'}
      </Notice>
      <Dialog
        open={Boolean(read)}
        title={`사진 ${count(read?.files ?? 0)}장을 직접 지우셨나요?`}
        onClose={() => setRead(undefined)}
        footer={
          <>
            <Button disabled={busy} onClick={() => answer(false)}>
              아니요, 그대로 두기
            </Button>
            <Button tone="primary" disabled={busy} onClick={() => answer(true)}>
              네, 제가 지웠습니다
            </Button>
          </>
        }
      >
        {read && read.folders.length > 0 && <p>폴더가 통째로 비었습니다: {read.folders.join(', ')}</p>}
        {read && <Paths label="사라진 사진" paths={read.paths} all={read.files} />}
        <p className="sui-muted">
          &lsquo;네&rsquo;를 고르면 갤러리에서도 빠집니다. 사진이 NAS에 돌아오면 다시 나타납니다.
        </p>
      </Dialog>
    </>
  );
}

function Paths({ label, paths, all }: { label: string; paths: readonly string[]; all: number }) {
  return (
    <>
      <ul className="cln-paths" aria-label={label}>
        {paths.map((path) => (
          <li key={path}>{path}</li>
        ))}
      </ul>
      {all > paths.length && <p className="sui-small sui-muted">이 밖에 {count(all - paths.length)}장이 더 있습니다.</p>}
    </>
  );
}

function Running({ running }: { running: RunningCheck }) {
  const known = running.of > 0;
  return (
    <div className="cln-check">
      <p>
        <b>{STEPS[running.step]}</b>
        {known && ` ${count(running.done)} / ${count(running.of)}장`}
      </p>
      <ProgressBar
        label="확인이 된 만큼"
        value={known ? running.done : undefined}
        max={running.of}
        still={running.step === 'waiting'}
      />
      <p className="sui-small sui-muted">이 화면을 닫아도 계속합니다. 수집도 그대로 이어집니다.</p>
    </div>
  );
}

const Row = ({ mark, path, children }: { mark: ReactNode; path: string; children?: ReactNode }) => (
  <li>
    {mark}
    <span>
      <span className="cln-name">{path}</span>
      {children}
    </span>
  </li>
);

function Report({ report, preview }: { report: CheckReport; preview: boolean }) {
  const numbers = [
    [report.files, 'NAS의 사진'],
    [report.added, preview ? '더할 사진' : '더한 사진'],
    [report.moved, '옮긴 사진'],
    [report.edited, '바뀐 사진'],
    [report.missing, '없어진 사진'],
  ] as const;
  const still = report.added + report.moved + report.edited + report.missing + report.unseen === 0;
  return (
    <>
      <div className="cln-numbers">
        {numbers.map(([value, label]) => (
          <Stat key={label} value={count(value)} label={label} />
        ))}
      </div>
      {still && report.problem_count === 0 && <p>달라진 것이 없습니다. NAS와 앱의 기록이 같습니다.</p>}
      {report.unseen > 0 && (
        <p>사진 {count(report.unseen)}장이 처음으로 보이지 않습니다. 다음 확인에서도 없으면 없어진 것으로 적습니다.</p>
      )}
      {report.later > 0 && <p>사진 {count(report.later)}장은 아직 쓰는 중이거나 차례가 오지 않아 다음에 확인합니다.</p>}
      {report.renamed_folders.length > 0 && (
        <Notice
          icon="folder"
          title="폴더 이름이 바뀌었습니다"
          actions={<ButtonLink href="/app/profiles">프로필에서 저장 폴더 바꾸기</ButtonLink>}
        >
          {report.renamed_folders.map(({ from, to }) => `${from} → ${to}`).join(', ')}. 프로필의 저장 폴더도 바꾸지 않으면 새
          사진은 옛 이름의 폴더에 저장됩니다.
        </Notice>
      )}
      {report.problems.length > 0 && (
        <section>
          <h3>살펴볼 것 {count(report.problem_count)}개</h3>
          <ul className="cln-found" aria-label="살펴볼 것">
            {report.problems.map((one) => (
              <Row key={`${one.kind} ${one.path}`} mark={<Icon name="triangle-alert" />} path={one.path}>
                <span className="sui-small sui-muted">
                  {PROBLEMS[one.kind].title}. {PROBLEMS[one.kind].todo}
                </span>
              </Row>
            ))}
          </ul>
        </section>
      )}
      {report.changes.length > 0 && (
        <details className="cln-changes">
          <summary>달라진 사진 보기</summary>
          <ul className="cln-found" aria-label="달라진 사진">
            {report.changes.map((one) => (
              <Row key={`${one.kind} ${one.path}`} mark={<Tag>{CHANGES[one.kind]}</Tag>} path={one.path}>
                {one.from && <span className="sui-small sui-muted">전에는 {one.from}</span>}
              </Row>
            ))}
          </ul>
        </details>
      )}
    </>
  );
}

function Ended({ run }: { run: EndedCheck }) {
  const preview = run.kind === 'preview';
  const title = preview ? '확인하면 이렇게 됩니다' : '마지막 결과';
  return (
    <Panel
      title={title}
      action={<Status tone={run.failed ? 'warn' : 'ok'}>{`${KINDS[run.kind]}, ${ago(new Date(run.ended_at))}`}</Status>}
      className="cln-result"
    >
      {preview && <p>미리 보기라서 아직 아무것도 바꾸지 않았습니다.</p>}
      {run.failed ? (
        <p>
          <b>{requestProblem(run.failed).title}</b> 확인하지 못해 기록을 그대로 두었습니다. NAS가 켜져 있는지 보고 다시 확인해
          주세요.
        </p>
      ) : (
        run.report && <Report report={run.report} preview={preview} />
      )}
    </Panel>
  );
}

const HOURS = [1, 3, 6, 12, 24];
const clock = (minutes: number) =>
  `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`;

function Schedule({ check, plan }: { check: ArchiveCheck; plan: Plan }) {
  const { schedule } = check;
  const [time, setTime] = useState(clock(schedule.full_at));
  useEffect(() => setTime(clock(schedule.full_at)), [schedule.full_at]);
  const hours = HOURS.includes(schedule.every_hours) ? HOURS : [...HOURS, schedule.every_hours].sort((a, b) => a - b);
  const keep = () => {
    const [hour = NaN, minute = NaN] = time.split(':').map(Number);
    const at = hour * 60 + minute;
    if (Number.isNaN(at)) setTime(clock(schedule.full_at));
    else if (at !== schedule.full_at) void plan({ full_at: at }).then((kept) => kept || setTime(clock(schedule.full_at)));
  };
  return (
    <Panel title="저절로 확인하기" className="cln-result">
      <SettingRow title="정한 시각에 확인" note={schedule.on ? '켜져 있습니다' : '꺼져 있어 직접 누를 때만 확인합니다'}>
        <Switch label="정한 시각에 확인" checked={schedule.on} onChange={(on) => void plan({ on })} />
      </SettingRow>
      {schedule.on && (
        <>
          <SettingRow
            title="달라진 것 찾기"
            note={check.next_quick ? `다음은 ${until(new Date(check.next_quick))}` : '목록만 비교해 금방 끝납니다'}
          >
            <Segmented
              label="달라진 것을 얼마마다 찾을지"
              options={hours.map((hour) => ({ value: String(hour), label: hour === 24 ? '하루' : `${hour}시간` }))}
              value={String(schedule.every_hours)}
              onChange={(value) => void plan({ every_hours: Number(value) })}
            />
          </SettingRow>
          <SettingRow
            title="모든 사진 다시 읽기"
            note={`날마다 이 시각부터 나누어 읽어 깨진 사진을 찾습니다. ${zoneName(check.zone)}${check.next_full ? `, 다음은 ${until(new Date(check.next_full))}` : ''}`}
          >
            <TextField
              label="모든 사진을 다시 읽기 시작할 시각"
              hideLabel
              type="time"
              value={time}
              onChange={(event) => setTime(event.target.value)}
              onBlur={keep}
            />
          </SettingRow>
        </>
      )}
      {check.full.of > 0 && (
        <p className="sui-small sui-muted">
          모든 사진 {count(check.full.of)}장 가운데 {count(check.full.done)}장까지 다시 읽었습니다. 다음에 이어서 읽습니다.
        </p>
      )}
      {check.full.finished_at && (
        <p className="sui-small sui-muted">모든 사진을 끝까지 읽은 때: {ago(new Date(check.full.finished_at))}</p>
      )}
    </Panel>
  );
}

export function NasCheck() {
  const { check, problem, refused, busy, read, send, plan } = useArchiveCheck();
  const failed = <NotRead problem={problem} again={read} />;
  if (!check) return problem ? failed : <Skeleton height={320} />;
  const run = (kind: CheckKind) => void send('run', { kind });
  const { running } = check;
  return (
    <div className="cln-nas">
      <div>
      {failed}
      <Refused problem={refused} />
      {check.question && <Question question={check.question} busy={busy} send={send} />}
      <Panel
        title={running ? KINDS[running.kind] : '지금 확인하기'}
        action={running ? <Status>하는 중</Status> : undefined}
      >
        {running ? (
          <Running running={running} />
        ) : (
          <div className="cln-check">
            <p>
              {check.last
                ? 'NAS에서 사진을 직접 정리하셨으면 눌러 주세요.'
                : '아직 확인한 적이 없습니다. 먼저 미리 보기로 무엇이 달라질지 볼 수 있습니다.'}
            </p>
            <div className="cln-actions">
              <Button tone="primary" icon="refresh-cw" disabled={busy} onClick={() => run('quick')}>
                지금 확인
              </Button>
              <Button disabled={busy} onClick={() => run('preview')}>
                미리 보기
              </Button>
              <Button tone="quiet" disabled={busy} onClick={() => run('full')}>
                모든 사진 다시 읽기
              </Button>
            </div>
            <p className="sui-small sui-muted">
              모든 사진 다시 읽기는 깨진 사진까지 찾습니다. 사진이 많으면 몇 시간이 걸려 나누어 합니다.
            </p>
          </div>
        )}
      </Panel>
      {check.preview && <Ended run={check.preview} />}
      {check.last && <Ended run={check.last} />}
      </div>
      <Schedule check={check} plan={plan} />
    </div>
  );
}
