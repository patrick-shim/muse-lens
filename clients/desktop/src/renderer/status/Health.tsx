import { Button, Empty, HealthPanel, Page, PageHead, Panel, ProblemNotice, ProblemPanel, Status, ago, count, situation, useNow } from '../../../../../ui/src';
import { ask } from '../parts/bridge';
import { useCommand } from '../parts/hooks';
import type { AppView, CaptionComputer, EngineView, Screen } from '../../shared/view';

const TONES: Record<CaptionComputer['state'], 'ok' | 'warn' | 'off'> = { using: 'ok', ready: 'ok', away: 'warn', left_out: 'off', unknown: 'off' };

/** Makes one file with the state and the records, and shows it in its folder. */
function Report() {
  const { busy, run } = useCommand();
  return (
    <Button icon="list-checks" disabled={busy} title="앱, 서버, 캡션 컴퓨터와 최근 오류를 점검해 파일 하나로 남깁니다. 비밀번호와 사진은 넣지 않고, 이 컴퓨터에만 저장합니다." onClick={() => run({ type: 'report' })}>
      점검 보고서 만들기
    </Button>
  );
}

/** Why nothing is known of the server yet, and what helps. */
function NotYet({ engine: { connection, trouble }, behind, go }: { engine: EngineView; /** The server is too old to tell. */ behind: boolean; go: (screen: Screen) => void }) {
  if (connection === 'needs_code')
    return (
      <Empty icon="server" title="아직 서버에 연결하지 않았습니다">
        <p>연결하면 서버와 저장 장치의 상태가 여기에 보입니다.</p>
        <Button tone="primary" onClick={() => go('settings')}>
          연결하기
        </Button>
      </Empty>
    );
  if (connection === 'problem' || connection === 'unread') {
    const { title, doing, youCan } = situation(trouble ?? 'server_lost');
    return (
      <Empty icon="server" title={title}>
        <p>{[doing, youCan].filter(Boolean).join(' ')}</p>
        <Button onClick={() => ask({ type: 'check-connection' })}>다시 확인</Button>
      </Empty>
    );
  }
  if (behind)
    return (
      <Empty icon="activity" title="이 서버는 상태를 알려 주지 못합니다">
        <p>서버를 업데이트하면 여기에 보입니다.</p>
      </Empty>
    );
  return <Empty icon="activity" title={connection === 'connected' ? '서버의 상태를 묻고 있습니다' : '서버에 연결하는 중입니다'} />;
}

/** How the server and what belongs to it does. */
export function Health({ view, go }: { view: AppView; go: (screen: Screen) => void }) {
  // The times go on also when nothing changes.
  const minute = useNow(60_000);
  const { health, engine } = view;
  // What came since the last minute is not of the future.
  const now = new Date(Math.max(minute, health?.at ?? 0));
  const computers = engine.captions?.computers ?? [];
  const wrong = health?.trouble && situation(health.trouble);
  return (
    <Page>
      <PageHead title="상태" lead={health?.at ? `서버의 상태를 ${ago(new Date(health.at), now)}에 확인했습니다.`.replace('방금에', '방금') : '서버와 저장 장치가 잘 돌아가는지 보여 줍니다.'}>
        <Report />
      </PageHead>
      {wrong && <ProblemNotice words={wrong} />}
      {view.mismatch && <ProblemNotice words={situation(view.mismatch)} />}
      {health ? (
        <>
          {health.parts.length > 0 && <HealthPanel parts={health.parts} now={now} />}
          {!health.trouble && <ProblemPanel problems={health.problems} now={now} />}
        </>
      ) : (
        <Panel>
          <NotYet engine={engine} behind={!!view.mismatch} go={go} />
        </Panel>
      )}
      {computers.length > 0 && (
        <Panel title={`캡션을 쓰는 컴퓨터 ${count(computers.length)}대`} action={<Button onClick={() => go('captions')}>캡션 열기</Button>}>
          <ul className="sui-problems" aria-label="캡션을 쓰는 컴퓨터">
            {computers.map((computer) => (
              <li key={computer.slot}>
                <div>
                  <b>{computer.name}</b>
                  <span>{computer.detail}</span>
                </div>
                <Status tone={TONES[computer.state]}>{computer.status}</Status>
              </li>
            ))}
          </ul>
        </Panel>
      )}
    </Page>
  );
}
