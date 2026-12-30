// The computers that collect: a new one is let in by comparing one number, and any of them can
// be disconnected. Open at home only.
import { useState } from 'react';
import {
  Button,
  ButtonLink,
  Dialog,
  Icon,
  ORDERS,
  STAND_TONES,
  Notice,
  Page,
  PageHead,
  Panel,
  Select,
  Skeleton,
  Status,
  Tag,
  TextField,
  ago,
  count,
  fileSize,
  isOrder,
  orderFailed,
  orderWaits,
  until,
} from 'muselens-ui';
import type { ComputerOrder, Computers, ConnectedComputer, Installer, WaitingComputer } from '../../../generated/web-v1';
import { NotRead, Refused } from '../base/reading';
import type { ComputersNow } from './data';

const SYSTEMS: Record<string, string> = { macos: 'Mac', windows: 'Windows' };
const system = ({ os_name, app_version }: Pick<ConnectedComputer, 'os_name' | 'app_version'>) =>
  `${SYSTEMS[os_name] ?? os_name}${app_version && `, 앱 ${app_version}`}`;
/** Read as two groups of three. */
const spaced = (digits: string) => `${digits.slice(0, 3)} ${digits.slice(3)}`;

/** On every screen, as the owner may be elsewhere when a computer asks. */
export function WaitingNotice({ now, onOpen }: { now: ComputersNow; onOpen: () => void }) {
  const [first, ...more] = now.facts?.waiting ?? [];
  return (
    first && (
      <Notice
        icon="monitor"
        title={more.length ? `컴퓨터 ${count(more.length + 1)}대가 연결을 기다립니다` : `새 컴퓨터가 연결을 기다립니다: ${first.name}`}
        actions={
          <Button tone="primary" onClick={onOpen}>
            번호 확인하기
          </Button>
        }
      >
        직접 연결하는 컴퓨터가 맞는지 번호를 보고 수락해 주세요.
      </Notice>
    )
  );
}

function Asking({ one, all, busy, send }: { one: WaitingComputer; all: readonly ConnectedComputer[] } & Pick<ComputersNow, 'busy' | 'send'>) {
  const accept = (same?: string) => void send(`requests/${one.request}/accept`, same ? { same } : {});
  const { known } = one;
  const others = all.filter(({ id }) => id !== known?.id);
  return (
    <Panel title={`새 컴퓨터가 연결을 기다립니다: ${one.name}`} action={<Tag>{system(one)}</Tag>} className="cmp-asking">
      <p className="cmp-digits" aria-label={`확인 번호 ${one.digits}`}>
        {spaced(one.digits)}
      </p>
      <p>
        그 컴퓨터의 앱에 <b>같은 번호</b>가 보이면 수락해 주세요. 다르거나 모르는 컴퓨터면 거절해 주세요.
      </p>
      {known?.same_machine && <p>전에 연결한 이 컴퓨터입니다. 묶음과 설정이 그대로 이어집니다.</p>}
      {known && !known.same_machine && (
        <p>
          전에 <b>{known.name}</b>이라는 이름으로 연결한 컴퓨터가 있습니다
          {known.last_seen ? ` (마지막으로 본 때: ${ago(new Date(known.last_seen))})` : ''}. 같은 컴퓨터면 하던 수집을 이어서
          합니다.
        </p>
      )}
      <div className="cln-actions">
        {known && !known.same_machine ? (
          <>
            <Button tone="primary" disabled={busy} onClick={() => accept(known.id)}>
              같은 컴퓨터로 수락
            </Button>
            <Button disabled={busy} onClick={() => accept()}>
              새 컴퓨터로 수락
            </Button>
          </>
        ) : (
          <Button tone="primary" disabled={busy} onClick={() => accept()}>
            수락
          </Button>
        )}
        <Button tone="quiet" disabled={busy} onClick={() => void send(`requests/${one.request}/decline`)}>
          거절
        </Button>
      </div>
      {!known?.same_machine && others.length > 0 && <Instead one={one} others={others} busy={busy} onAccept={accept} />}
      <p className="sui-small sui-muted">{until(new Date(one.until))}까지 답하지 않으면 요청이 저절로 없어집니다.</p>
    </Panel>
  );
}

const setsOf = ({ sets }: ConnectedComputer) => (sets ? `, 묶음 ${count(sets)}개` : '');

/** The new one takes the place of one that is no longer used, with its sets. */
function Instead({ one, others, busy, onAccept }: { one: WaitingComputer; others: readonly ConnectedComputer[]; busy: boolean; onAccept: (same: string) => void }) {
  const [old, setOld] = useState('');
  const chosen = others.find(({ id }) => id === old);
  return (
    <details className="cln-changes">
      <summary>쓰던 컴퓨터를 바꾸는 것이면</summary>
      <Select label="이제 쓰지 않는 컴퓨터" value={old} onChange={setOld} options={[{ value: '', label: '고르세요' }, ...others.map((other) => ({ value: other.id, label: `${other.name}${setsOf(other)}` }))]} />
      <p className="sui-muted">
        {`묶음과 설정이 ${one.name}에서 이어집니다.${chosen?.connected ? ` ${chosen.name}의 연결은 바로 끊깁니다.` : ''}`}
      </p>
      <Button disabled={busy || !chosen} onClick={() => chosen && onAccept(chosen.id)}>
        이 컴퓨터로 바꾸기
      </Button>
    </details>
  );
}

/** What the app on it says of itself, and what became of what was asked of it. */
function Now({ one: { name, said, ordered } }: { one: ConnectedComputer }) {
  const failed = orderFailed(name, ordered);
  return (
    <>
      {said && <Status tone={STAND_TONES[said.stands] ?? 'off'}>{orderWaits(ordered) ?? said.words}</Status>}
      {failed && <span className="sui-small web-pace">{failed}</span>}
    </>
  );
}

function Row({ one, busy, onOrder, onName, onDisconnect, onSets }: { one: ConnectedComputer; busy?: boolean; onOrder?: (order: ComputerOrder) => void; onName?: () => void; onDisconnect?: () => void; /** Its sets stayed with it. */ onSets?: () => void }) {
  return (
    <li>
      <div>
        <b>{one.name}</b>
        <span className="sui-small sui-muted">
          {system(one)}, {one.last_seen ? `마지막으로 본 때: ${ago(new Date(one.last_seen))}` : '아직 온 적이 없습니다'}
          {setsOf(one)}
        </span>
        {onOrder && <Now one={one} />}
      </div>
      <div className="cmp-does">
        {onOrder &&
          !orderWaits(one.ordered) &&
          one.said?.takes.filter(isOrder).map((order) => (
            <Button key={order} icon={ORDERS[order].icon} disabled={busy} onClick={() => onOrder(order)}>
              {ORDERS[order].name}
            </Button>
          ))}
        {onName && (
          <Button tone="quiet" onClick={onName}>
            이름 바꾸기
          </Button>
        )}
        {onDisconnect && (
          <Button tone="quiet" onClick={onDisconnect}>
            연결 끊기
          </Button>
        )}
        {onSets && (
          <Button tone="quiet" onClick={onSets}>
            묶음 옮기기
          </Button>
        )}
      </div>
    </li>
  );
}

function Installers({ all }: { all: readonly Installer[] }) {
  return (
    <span className="cmp-apps">
      {all.map(({ os_name, version, file, bytes }) => (
        <ButtonLink key={file} icon="save" href={`/web/v1/computers/installers/${encodeURIComponent(file)}`} download>
          {`${SYSTEMS[os_name] ?? os_name}용 앱 ${version} (${fileSize(bytes)})`}
        </ButtonLink>
      ))}
    </span>
  );
}

function HowTo({ address, installers, first }: Pick<Computers, 'address' | 'installers'> & { first: boolean }) {
  return (
    <Panel title={first ? '첫 컴퓨터 연결하기' : '컴퓨터 더 연결하기'}>
      <ol className="cmp-steps">
        {installers.length > 0 && (
          <li>
            <span>
              연결할 컴퓨터에 앱이 없으면 그 컴퓨터에서 이 화면을 열고 앱을 받아 설치합니다.
              <Installers all={installers} />
            </span>
          </li>
        )}
        <li>
          <span>연결할 Mac이나 PC에서 MuseLens 앱을 엽니다.</span>
        </li>
        <li>
          <span>
            앱에 이 주소를 넣습니다.
            <code className="cmp-address">{address}</code>
          </span>
        </li>
        <li>
          <span>이 화면에 뜨는 번호가 앱의 번호와 같으면 수락합니다.</span>
        </li>
      </ol>
    </Panel>
  );
}

export function ComputersScreen({ now }: { now: ComputersNow }) {
  const { facts, problem, refused, busy, read, send } = now;
  const [leaving, setLeaving] = useState<ConnectedComputer>();
  const [naming, setNaming] = useState<ConnectedComputer>();
  const connected = facts?.computers.filter((one) => one.connected) ?? [];
  const before = facts?.computers.filter((one) => !one.connected) ?? [];
  return (
    <Page>
      <PageHead title="컴퓨터" lead="사진을 받는 Mac과 PC입니다. 새 컴퓨터는 번호만 확인하면 연결됩니다." />
      <div className="cmp">
        <NotRead problem={problem} again={read} />
        <Refused problem={refused} />
        {!facts && !problem && <Skeleton height={320} />}
        {facts?.waiting.map((one) => <Asking key={one.request} one={one} all={facts.computers} busy={busy} send={send} />)}
        {facts && (
          <div className="web-halves">
          <Panel title="연결된 컴퓨터" action={connected.length > 0 && <Status tone="ok">{`${count(connected.length)}대`}</Status>}>
            {connected.length ? (
              <ul className="web-list" aria-label="연결된 컴퓨터">
                {connected.map((one) => (
                  <Row key={one.id} one={one} busy={busy} onOrder={(order) => void send(`${one.id}/order`, { order })} onName={() => setNaming(one)} onDisconnect={() => setLeaving(one)} />
                ))}
              </ul>
            ) : (
              <p className="cmp-none">
                <Icon name="monitor" /> 아직 연결된 컴퓨터가 없습니다. 순서대로 연결해 주세요.
              </p>
            )}
            {before.length > 0 && (
              <details className="cln-changes">
                <summary>연결을 끊은 컴퓨터 {count(before.length)}대</summary>
                <ul className="web-list" aria-label="연결을 끊은 컴퓨터">
                  {before.map((one) => (
                    <Row key={one.id} one={one} {...(one.sets ? { onSets: () => setLeaving(one) } : {})} />
                  ))}
                </ul>
              </details>
            )}
          </Panel>
          <HowTo address={facts.address} installers={facts.installers ?? []} first={!connected.length} />
          </div>
        )}
      </div>
      {naming && <Naming key={naming.id} one={naming} busy={busy} send={send} onClose={() => setNaming(undefined)} />}
      {leaving && <Leaving key={leaving.id} one={leaving} others={connected.filter(({ id }) => id !== leaving.id)} busy={busy} send={send} onClose={() => setLeaving(undefined)} />}
    </Page>
  );
}

/** What this screen, the apps and the notices call it. */
function Naming({ one, busy, send, onClose }: { one: ConnectedComputer; onClose: () => void } & Pick<ComputersNow, 'busy' | 'send'>) {
  const [name, setName] = useState(one.name);
  const wanted = name.trim();
  return (
    <Dialog open title={`${one.name}의 이름 바꾸기`} onClose={onClose}>
      <form
        className="cmp-naming"
        onSubmit={(event) => {
          event.preventDefault();
          void send(`${one.id}/name`, { name: wanted });
          onClose();
        }}
      >
        <TextField label="새 이름" note="이 화면과 모든 앱에 이 이름으로 보입니다." value={name} maxLength={64} autoFocus autoComplete="off" spellCheck={false} onChange={(event) => setName(event.target.value)} />
        <div className="cln-actions">
          <Button tone="primary" type="submit" disabled={busy || !wanted || wanted === one.name}>
            바꾸기
          </Button>
          <Button onClick={onClose}>그대로 두기</Button>
        </div>
      </form>
    </Dialog>
  );
}

const STAY = 'stay';
const END = 'end';
/** Disconnects it, or only says what becomes of the sets of one that is not connected any more. */
function Leaving({ one, others, busy, send, onClose }: { one: ConnectedComputer; others: readonly ConnectedComputer[]; onClose: () => void } & Pick<ComputersNow, 'busy' | 'send'>) {
  const { connected } = one;
  const [sets, setSets] = useState(STAY);
  const body = sets === STAY ? {} : sets === END ? { sets_end: true } : { sets_to: sets };
  return (
    <Dialog
      open
      title={connected ? `${one.name}의 연결을 끊을까요?` : `${one.name}의 묶음을 어떻게 할까요?`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>그대로 두기</Button>
          <Button
            tone="primary"
            disabled={busy || (!connected && sets === STAY)}
            onClick={() => {
              void send(`${one.id}/disconnect`, body);
              onClose();
            }}
          >
            {connected ? '연결 끊기' : sets === END ? '묶음 지우기' : '묶음 옮기기'}
          </Button>
        </>
      }
    >
      {connected && <p>그 컴퓨터는 바로 수집을 멈추고, 받던 프로필은 다른 컴퓨터가 이어서 받을 수 있습니다.</p>}
      {!!one.sets && (
        <Select
          label={`주기마다 받던 묶음 ${count(one.sets)}개`}
          value={sets}
          onChange={setSets}
          options={[
            { value: STAY, label: connected ? '남겨 두고 나중에 정하기' : '고르세요' },
            ...others.map(({ id, name }) => ({ value: id, label: `${name}에서 이어 받기` })),
            { value: END, label: '지우고 전체 수집에서 받기' },
          ]}
        />
      )}
      <p className="sui-muted">저장한 사진은 그대로 있습니다.{connected && ' 다시 쓰려면 그 컴퓨터의 앱에서 연결을 요청하면 됩니다.'}</p>
    </Dialog>
  );
}
