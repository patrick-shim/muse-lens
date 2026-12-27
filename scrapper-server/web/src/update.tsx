// The version of the server, and the few moments of an update that need the owner.
import { useRef, useState } from 'react';
import { Button, Notice, Panel, Status, ago, requestProblem } from 'scrapper-ui';
import type { ServerUpdate, UpdateProblem } from '../../generated/web-v1';
import { change, isProblem } from './api';

type Words = { title: string; text: string };

/** Problems that the owner should see at once. The server goes on working with all but the last. */
const PROBLEMS: Record<Exclude<UpdateProblem, 'unreachable'>, Words> = {
  access_refused: {
    title: '새 버전을 확인할 수 없습니다',
    text: 'GitHub 접근 키가 없거나 끝났습니다. 서버는 지금 버전으로 계속 동작합니다.',
  },
  not_genuine: {
    title: '게시된 새 버전을 믿을 수 없어 설치하지 않았습니다',
    text: '서명이나 파일 내용이 맞지 않습니다. 다시 게시해 주세요. 서버는 지금 버전으로 계속 동작합니다.',
  },
  not_fitting: {
    title: '새 버전을 이 서버에 설치할 수 없습니다',
    text: '아무것도 바꾸지 않았습니다. 서버는 지금 버전으로 계속 동작합니다.',
  },
  backup_failed: {
    title: '백업하지 못해 새 버전을 설치하지 않았습니다',
    text: '백업 폴더의 남은 공간을 확인해 주세요. 서버는 지금 버전으로 계속 동작합니다.',
  },
  went_back: {
    title: '새 버전에 문제가 있어 이전 버전으로 되돌렸습니다',
    text: '서버는 이전 버전으로 계속 동작합니다. 고친 버전을 게시하면 저절로 설치합니다.',
  },
  needs_help: {
    title: '서버 업데이트를 마치지 못했습니다',
    text: '이전 버전을 다시 켜는 중입니다. 계속 이 상태이면 서버 컴퓨터를 확인해 주세요.',
  },
};
/** Asking again helps only where the release itself was refused. */
const AGAIN: readonly UpdateProblem[] = ['went_back', 'backup_failed', 'not_fitting'];

/** What the update does at the moment, in one line. */
function doing(update: ServerUpdate): string {
  const next = update.next?.version;
  if (!update.automatic) return '자동 업데이트가 켜져 있지 않습니다.';
  switch (update.state) {
    case 'fetching':
      return `새 버전(${next})을 내려받고 있습니다.`;
    case 'waiting_for_owner':
      return `새 버전(${next})이 확인을 기다립니다.`;
    case 'waiting_for_work':
      return `하던 수집이 끝나면 새 버전(${next})을 설치합니다.`;
    case 'installing':
      return `새 버전(${next})을 설치하고 있습니다. 잠깐 연결이 끊깁니다.`;
    default:
      if (update.problem === 'unreachable') return 'GitHub에 닿지 않습니다. 저절로 다시 확인합니다.';
      return update.problem ? '이 버전을 계속 씁니다.' : '최신 버전입니다.';
  }
}

/** Sends the answer and says when that did not work. */
function useAnswer(update: ServerUpdate, done: () => void) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string>();
  // The answer is taken by the next pass of the updater, a moment later.
  const [agreed, setAgreed] = useState<number>();
  const build = update.next?.build;
  const send = async () => {
    if (build === undefined) return;
    setBusy(true);
    setFailed(undefined);
    try {
      await change<ServerUpdate>('POST', '/web/v1/update/agree', { build });
      setAgreed(build);
    } catch (error) {
      if (!isProblem(error)) throw error;
      setFailed(requestProblem(error.code).title);
    } finally {
      setBusy(false);
      done();
    }
  };
  return { send, busy, failed, agreed: agreed !== undefined && agreed === build };
}

export function UpdateNotice({ update, read }: { update: ServerUpdate | undefined; read: () => void }) {
  // The first version that this page saw is the version it belongs to.
  const own = useRef<number | undefined>(undefined);
  own.current ??= update?.build;
  return (
    <>
      {update && own.current !== update.build && (
        <Notice
          tone="ok"
          title={`서버가 새 버전(${update.version})으로 바뀌었습니다`}
          actions={<Button onClick={() => location.reload()}>새로 고침</Button>}
        >
          새로 고치면 새 화면을 씁니다.
        </Notice>
      )}
      {update && <Asking update={update} read={read} />}
    </>
  );
}

function Asking({ update, read }: { update: ServerUpdate; read: () => void }) {
  const answer = useAnswer(update, read);
  const next = update.next;
  const failed = answer.failed && <span role="alert"> {answer.failed}</span>;
  if (update.state === 'waiting_for_owner' && next)
    return (
      <Notice
        tone="warn"
        title={`새 버전(${next.version})을 설치할까요?`}
        actions={
          <Button tone="primary" disabled={answer.busy || answer.agreed} onClick={() => void answer.send()}>
            {answer.agreed ? '곧 설치합니다' : '설치'}
          </Button>
        }
      >
        데이터베이스의 구조가 바뀌는 버전입니다. 하던 수집이 끝나면 먼저 백업하고 설치합니다. 문제가
        생기면 지금 버전으로 되돌립니다.{failed}
      </Notice>
    );
  const problem = update.problem;
  if (!problem || problem === 'unreachable') return null;
  return (
    <Notice
      tone={problem === 'needs_help' ? 'bad' : 'warn'}
      title={PROBLEMS[problem].title}
      {...(next && AGAIN.includes(problem)
        ? {
            actions: (
              <Button disabled={answer.busy || answer.agreed} onClick={() => void answer.send()}>
                {answer.agreed ? '곧 다시 합니다' : `${next.version} 다시 설치`}
              </Button>
            ),
          }
        : {})}
    >
      {PROBLEMS[problem].text}
      {failed}
    </Notice>
  );
}

export function VersionPanel({ update, now }: { update: ServerUpdate; now: Date }) {
  const moving = ['fetching', 'waiting_for_work', 'installing'].includes(update.state ?? '');
  const notes = update.state === 'up_to_date' && !update.problem ? [] : (update.next?.notes ?? []);
  return (
    <Panel
      title={`서버 ${update.version}`}
      action={
        <Status tone={!update.automatic ? 'off' : update.problem || update.next ? 'warn' : 'ok'}>
          {moving ? '업데이트 중' : !update.automatic ? '수동' : update.next ? '새 버전 있음' : '최신'}
        </Status>
      }
    >
      <p>{doing(update)}</p>
      {notes.length > 0 && (
        <ul aria-label="새 버전에서 바뀐 것">
          {notes.map((note, index) => (
            <li key={index}>{note}</li>
          ))}
        </ul>
      )}
      <p className="sui-small sui-muted">
        빌드 {update.build}
        {update.checked_at && ` · ${ago(new Date(update.checked_at), now)} 확인`}
      </p>
    </Panel>
  );
}
