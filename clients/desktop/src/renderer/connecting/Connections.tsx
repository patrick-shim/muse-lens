import { useState, type ReactNode } from 'react';
import { Button, Dialog, Icon, Notice, Panel, SettingRow, Status } from '../../../../../ui/src';
import type { AppView } from '../../shared/view';
import { ask } from '../parts/bridge';
import { Enroll } from './Enroll';
import { Leaving, OwnName } from './OwnComputer';
import { VersionFacts } from '../parts/Version';

const CONNECTION = {
  connected: ['ok', '연결됨'],
  checking: ['off', '확인하는 중'],
  problem: ['warn', '닿지 않음'],
  unread: ['warn', '답을 읽지 못함'],
  needs_code: ['warn', '연결하지 않음'],
} as const;

type Shown = { view: AppView; open: boolean; onClose: () => void };

/** What this app is connected with, each with what can be done about it. */
export function Connections({ view, onCollect }: { view: AppView; /** The sign-in is on the collect screen. */ onCollect: () => void }) {
  const [open, setOpen] = useState<'server' | 'instagram' | 'update'>();
  const close = () => setOpen(undefined);
  const [tone, words] = CONNECTION[view.engine.connection];
  return (
    <Panel title="연결과 버전">
      <LinkRow title="서버" onClick={() => setOpen('server')}>
        <Status tone={tone}>{words}</Status>
      </LinkRow>
      <LinkRow title="인스타그램" onClick={() => setOpen('instagram')}>
        {view.signedIn === undefined ? <span>확인하는 중</span> : <Status tone={view.signedIn ? 'ok' : 'warn'}>{view.signedIn ? '로그인됨' : '로그인 필요'}</Status>}
      </LinkRow>
      <LinkRow title="버전과 업데이트" onClick={() => setOpen('update')}>
        <span>{view.update?.title ?? `${view.version} 버전을 쓰고 있습니다`}</span>
      </LinkRow>
      <Server view={view} open={open === 'server'} onClose={close} />
      <Instagram view={view} open={open === 'instagram'} onClose={close} onCollect={onCollect} />
      <Dialog open={open === 'update'} title="버전과 업데이트" onClose={close}>
        <VersionFacts view={view} />
      </Dialog>
    </Panel>
  );
}

function Server({ view, open, onClose }: Shown) {
  const { engine } = view;
  /** Another address is to be typed in, although there is a connection. */
  const [moving, setMoving] = useState(false);
  const [tone, words] = CONNECTION[engine.connection];
  return (
    <Dialog
      open={open}
      title="서버"
      onClose={() => {
        onClose();
        setMoving(false);
      }}
    >
      {engine.joining.needed || moving ? (
        <Enroll joining={engine.joining} />
      ) : (
        <>
          <SettingRow title="상태">
            <Status tone={tone}>{words}</Status>
          </SettingRow>
          {engine.joining.problem && (
            <Notice tone="warn" title="새로 요청한 연결은 되지 않았습니다">
              {engine.joining.problem} 지금 연결은 그대로 있습니다.
            </Notice>
          )}
          <p className="sui-muted">서버는 프로필을 관리하고, 받은 사진을 저장합니다.</p>
          <Button icon="refresh-cw" disabled={engine.connection === 'checking'} onClick={() => ask({ type: 'check-connection' })}>
            다시 확인
          </Button>
          {view.serverCan?.includes('name_computer') && <OwnName key={view.engine.joining.computer} name={view.engine.joining.computer} />}
          <SettingRow title="서버 주소 바꾸기" note="서버의 주소가 바뀌었거나 다른 서버를 쓸 때 바꿉니다. 같은 서버면 수락 없이 바로 이어지고, 새로 연결될 때까지 지금 연결은 그대로 있습니다.">
            <Button disabled={view.run.state === 'working'} onClick={() => setMoving(true)}>
              바꾸기
            </Button>
          </SettingRow>
          {view.serverCan?.includes('leave_server') && <Leaving view={view} />}
          {view.run.state === 'working' && <p className="sui-small sui-muted">받는 중에는 바꿀 수 없습니다. 먼저 일시정지해 주세요.</p>}
        </>
      )}
    </Dialog>
  );
}

function Instagram({ view, open, onClose, onCollect }: Shown & { onCollect: () => void }) {
  return (
    <Dialog open={open} title="인스타그램" onClose={onClose}>
      <p className="sui-muted">내 계정으로 로그인한 상태로 사진을 봅니다. 로그인은 이 컴퓨터에만 있습니다.</p>
      <SettingRow title={view.signedIn ? '다른 계정으로 로그인' : '로그인'} note={view.signedIn ? '지금 계정에서 로그아웃하고 로그인 화면을 엽니다.' : '로그인 화면을 엽니다.'}>
        <Button
          icon="user-round"
          disabled={view.run.state === 'working' || view.run.state === 'waiting'}
          onClick={() => {
            ask({ type: 'switch-account' });
            onClose();
            onCollect();
          }}
        >
          {view.signedIn ? '계정 바꾸기' : '로그인하기'}
        </Button>
      </SettingRow>
      <SettingRow title="인스타그램 화면 직접 열기" note="인스타그램이 무언가를 물을 때 직접 누르고 입력합니다. 받는 중이면 잠시 멈췄다가 이어서 받습니다.">
        <Button
          icon="hand"
          disabled={view.engine.byHand !== undefined}
          onClick={() => {
            ask({ type: 'open-instagram' });
            onClose();
            onCollect();
          }}
        >
          열기
        </Button>
      </SettingRow>
      {(view.run.state === 'working' || view.run.state === 'waiting') && <p className="sui-small sui-muted">받는 중에는 계정을 바꿀 수 없습니다. 먼저 일시정지해 주세요.</p>}
    </Dialog>
  );
}

function LinkRow({ title, onClick, children }: { title: string; onClick: () => void; children: ReactNode }) {
  return (
    <button className="link-row" onClick={onClick}>
      {title}
      <span className="sui-small sui-muted">{children}</span>
      <Icon name="chevron-right" />
    </button>
  );
}
