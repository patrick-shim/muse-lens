import { Button, Icon, PRODUCT_NAME, type IconName } from '../../../../ui/src';
import type { AppView, UpdateView } from '../shared/view';
import { ask } from './bridge';
import { logo } from './logo';

const LOOKS: Record<UpdateView['state'], IconName> = {
  unknown: 'clock',
  latest: 'check',
  fetching: 'refresh-cw',
  ready: 'sparkles',
  installing: 'refresh-cw',
  failed: 'triangle-alert',
};
/** Before this computer is connected, nobody can tell. */
const NOBODY: UpdateView = { state: 'unknown', title: '아직 새 버전을 받지 않습니다', text: '서버와 연결하면 스스로 최신 버전으로 바뀝니다.', now: false };

/** While its version is not known. */
const SERVER = { connected: '버전을 모릅니다', checking: '확인하는 중', problem: '닿지 않습니다', unread: '답을 읽지 못했습니다', needs_code: '연결하면 보입니다' } as const;

/** Always in the bar: the version, which opens a card about it. */
export function Version({ view }: { view: AppView }) {
  const { state } = view.update ?? NOBODY;
  const fresh = state === 'ready' || state === 'fetching' || state === 'installing';
  return (
    <>
      <button className="version" popoverTarget="version-card" data-state={state} aria-label={`버전 ${view.version}${fresh || state === 'failed' ? `, ${view.update!.title}` : ''}`} title="버전 정보">
        {view.version}
        {fresh && <i />}
      </button>
      <section id="version-card" className="version-card" popover="auto" aria-label="버전 정보">
        <VersionFacts view={view} />
      </section>
    </>
  );
}

/** The card itself, also in the settings: whether it is the newest, what is new in it, and the server beside it. */
export function VersionFacts({ view }: { view: AppView }) {
  const update = view.update ?? NOBODY;
  const { connection } = view.engine;
  return (
    <div className="version-facts">
      <header>
        <img src={logo} alt="" />
        <div>
          <b>{view.version}</b>
          <span>
            {PRODUCT_NAME}, 빌드 {view.build}
          </span>
        </div>
      </header>
      <div className="version-state" data-state={update.state}>
        <span>
          <Icon name={LOOKS[update.state]} />
        </span>
        <div>
          <b>{update.title}</b>
          <p>{update.text}</p>
          {update.now && (
            <Button tone="primary" onClick={() => ask({ type: 'update-now' })}>
              지금 바꾸기
            </Button>
          )}
        </div>
      </div>
      {view.notes.length > 0 && (
        <div className="version-notes">
          <h3>이번 버전에서 바뀐 것</h3>
          <ul>
            {view.notes.map((note) => (
              <li key={note}>{note}</li>
            ))}
          </ul>
        </div>
      )}
      <p className="version-server">
        서버
        <b>{view.serverVersion ?? <span>{SERVER[connection]}</span>}</b>
      </p>
    </div>
  );
}
