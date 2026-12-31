// The computers that collect: a new one is let in by comparing one number, and any of them can
// be disconnected. Open at home only.
import { useState } from 'react';
import {
  Button,
  ButtonLink,
  Dialog,
  Icon,
  NEWEST_RELEASE,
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
  fileSize,
  isOrder,
  orderFailed,
  orderWaits,
  until,
} from 'muselens-ui';
import type { ComputerOrder, Computers, ConnectedComputer, Installer, WaitingComputer } from '../../../generated/web-v1';
import { NotRead, Refused } from '../base/reading';
import { GoButton } from '../base/link';
import { leadsTo, SCREENS } from '../frame/screens';
import type { ComputersNow } from './data';
import { say } from '../words/say';

const SYSTEMS: Record<string, string> = { macos: 'Mac', windows: 'Windows' };
const system = ({ os_name, app_version }: Pick<ConnectedComputer, 'os_name' | 'app_version'>) =>
  app_version ? say('{system}, app {version}', { system: SYSTEMS[os_name] ?? os_name, version: app_version }) : (SYSTEMS[os_name] ?? os_name);
/** Read as two groups of three. */
const spaced = (digits: string) => `${digits.slice(0, 3)} ${digits.slice(3)}`;

/** On every screen, as the owner may be elsewhere when a computer asks. */
export function WaitingNotice({ now }: { now: ComputersNow }) {
  const [first, ...more] = now.facts?.waiting ?? [];
  return (
    first && (
      <Notice
        icon="monitor"
        title={more.length ? say('{count} computer wants to connect|{count} computers want to connect', { count: more.length + 1 }) : say('A new computer wants to connect: {name}', { name: first.name })}
        actions={
          <GoButton href={leadsTo('computers')}>{say('Compare the number')}</GoButton>
        }
      >
        {say('Compare the number and accept it if it is a computer of yours.')}
      </Notice>
    )
  );
}

function Asking({ one, all, busy, send }: { one: WaitingComputer; all: readonly ConnectedComputer[] } & Pick<ComputersNow, 'busy' | 'send'>) {
  const accept = (same?: string) => void send(`requests/${one.request}/accept`, same ? { same } : {});
  const { known } = one;
  const others = all.filter(({ id }) => id !== known?.id);
  return (
    <Panel title={say('A new computer wants to connect: {name}', { name: one.name })} action={<Tag>{system(one)}</Tag>} className="cmp-asking">
      <p className="cmp-digits" aria-label={say('Number {digits}', { digits: one.digits })}>
        {spaced(one.digits)}
      </p>
      <p>
        {say('Accept it if the app on that computer shows the same number. Decline it if the number differs or you do not know the computer.')}
      </p>
      {known?.same_machine && <p>{say('This computer was connected before. Its sets and settings continue as they were.')}</p>}
      {known && !known.same_machine && (
        <p>
          {say('A computer named {name} was connected before.', { name: known.name })}{' '}
          {known.last_seen && `${say('Last seen {when}', { when: ago(new Date(known.last_seen)) })}. `}
          {say('If it is the same one, its collections continue.')}
        </p>
      )}
      <div className="cln-actions">
        {known && !known.same_machine ? (
          <>
            <Button tone="primary" disabled={busy} onClick={() => accept(known.id)}>
              {say('Accept as the same computer')}
            </Button>
            <Button disabled={busy} onClick={() => accept()}>
              {say('Accept as a new computer')}
            </Button>
          </>
        ) : (
          <Button tone="primary" disabled={busy} onClick={() => accept()}>
            {say('Accept')}
          </Button>
        )}
        <Button tone="quiet" disabled={busy} onClick={() => void send(`requests/${one.request}/decline`)}>
          {say('Decline')}
        </Button>
      </div>
      {!known?.same_machine && others.length > 0 && <Instead one={one} others={others} busy={busy} onAccept={accept} />}
      <p className="sui-small sui-muted">{say('Without an answer the request goes away {when}.', { when: until(new Date(one.until)) })}</p>
    </Panel>
  );
}

const setsOf = ({ sets }: ConnectedComputer) => (sets ? say('{count} set|{count} sets', { count: sets }) : '');

/** The new one takes the place of one that is no longer used, with its sets. */
function Instead({ one, others, busy, onAccept }: { one: WaitingComputer; others: readonly ConnectedComputer[]; busy: boolean; onAccept: (same: string) => void }) {
  const [old, setOld] = useState('');
  const chosen = others.find(({ id }) => id === old);
  return (
    <details className="cln-changes">
      <summary>{say('If it replaces a computer')}</summary>
      <Select label={say('The computer that is no longer used')} value={old} onChange={setOld} options={[{ value: '', label: say('Choose') }, ...others.map((other) => ({ value: other.id, label: [other.name, setsOf(other)].filter(Boolean).join(', ') }))]} />
      <p className="sui-muted">
        {say('Its sets and settings continue on {name}.', { name: one.name })}
        {chosen?.connected && ` ${say('{name} is disconnected at once.', { name: chosen.name })}`}
      </p>
      <Button disabled={busy || !chosen} onClick={() => chosen && onAccept(chosen.id)}>
        {say('Replace it')}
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
          {[system(one), one.last_seen ? say('Last seen {when}', { when: ago(new Date(one.last_seen)) }) : say('Not seen yet'), setsOf(one)].filter(Boolean).join(', ')}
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
            {say('Rename')}
          </Button>
        )}
        {onDisconnect && (
          <Button tone="quiet" onClick={onDisconnect}>
            {say('Disconnect')}
          </Button>
        )}
        {onSets && (
          <Button tone="quiet" onClick={onSets}>
            {say('Move its sets')}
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
          {say('App for {system} {version} ({size})', { system: SYSTEMS[os_name] ?? os_name, version, size: fileSize(bytes) })}
        </ButtonLink>
      ))}
    </span>
  );
}

function NewestRelease() {
  return (
    <span className="cmp-apps">
      <ButtonLink icon="external-link" href={NEWEST_RELEASE} target="_blank" rel="noreferrer">
        {say('Get the app from GitHub')}
      </ButtonLink>
    </span>
  );
}

function HowTo({ address, installers, first }: Pick<Computers, 'address' | 'installers'> & { first: boolean }) {
  return (
    <Panel title={first ? say('Connect the first computer') : say('Connect another computer')}>
      <ol className="cmp-steps">
        <li>
          <span>
            {say('If the computer has no app yet, open this page on it, download the app and install it.')}
            {/* A server has the installers only after its first update. */}
            {installers.length > 0 ? <Installers all={installers} /> : <NewestRelease />}
          </span>
        </li>
        <li>
          <span>{say('Open the MuseLens app on the Mac or PC.')}</span>
        </li>
        <li>
          <span>
            {say('Enter this address in the app.')}
            <code className="cmp-address">{address}</code>
          </span>
        </li>
        <li>
          <span>{say('Accept it here if the number is the one that the app shows.')}</span>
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
      <PageHead title={SCREENS.computers.label} lead={say('The Macs and PCs that get the photos. A new one is connected by comparing one number.')} />
      <div className="cmp">
        <NotRead problem={problem} again={read} />
        <Refused problem={refused} />
        {!facts && !problem && <Skeleton height={320} />}
        {facts?.waiting.map((one) => <Asking key={one.request} one={one} all={facts.computers} busy={busy} send={send} />)}
        {facts && (
          <div className="web-halves">
            <Panel title={say('Connected computers')} action={connected.length > 0 && <Status tone="ok">{say('{count} connected', { count: connected.length })}</Status>}>
              {connected.length ? (
                <ul className="web-list" aria-label={say('Connected computers')}>
                  {connected.map((one) => (
                    <Row key={one.id} one={one} busy={busy} onOrder={(order) => void send(`${one.id}/order`, { order })} onName={() => setNaming(one)} onDisconnect={() => setLeaving(one)} />
                  ))}
                </ul>
              ) : (
                <p className="cmp-none">
                  <Icon name="monitor" /> {say('No computer is connected yet. Follow the steps.')}
                </p>
              )}
              {before.length > 0 && (
                <details className="cln-changes">
                  <summary>{say('{count} disconnected computer|{count} disconnected computers', { count: before.length })}</summary>
                  <ul className="web-list" aria-label={say('Computers that were disconnected')}>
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
    <Dialog open title={say('Rename {name}', { name: one.name })} onClose={onClose}>
      <form
        className="cmp-naming"
        onSubmit={(event) => {
          event.preventDefault();
          void send(`${one.id}/name`, { name: wanted });
          onClose();
        }}
      >
        <TextField label={say('New name')} note={say('This page and every app show it by this name.')} value={name} maxLength={64} autoFocus autoComplete="off" spellCheck={false} onChange={(event) => setName(event.target.value)} />
        <div className="cln-actions">
          <Button tone="primary" type="submit" disabled={busy || !wanted || wanted === one.name}>
            {say('Change')}
          </Button>
          <Button onClick={onClose}>{say('Leave it')}</Button>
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
      title={connected ? say('Disconnect {name}?', { name: one.name }) : say('What becomes of the sets of {name}?', { name: one.name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{say('Leave it')}</Button>
          <Button
            tone="primary"
            disabled={busy || (!connected && sets === STAY)}
            onClick={() => {
              void send(`${one.id}/disconnect`, body);
              onClose();
            }}
          >
            {connected ? say('Disconnect') : sets === END ? say('End its sets') : say('Move its sets')}
          </Button>
        </>
      }
    >
      {connected && <p>{say('It stops collecting at once, and other computers may continue with its profiles.')}</p>}
      {!!one.sets && (
        <Select
          label={say('{count} set that it collects regularly|{count} sets that it collects regularly', { count: one.sets })}
          value={sets}
          onChange={setSets}
          options={[
            { value: STAY, label: connected ? say('Keep them and decide later') : say('Choose') },
            ...others.map(({ id, name }) => ({ value: id, label: say('Go on on {name}', { name }) })),
            { value: END, label: say('End them and collect the profiles with all others') },
          ]}
        />
      )}
      <p className="sui-muted">{say('The photos that were saved stay.')} {connected && say('To use it again, ask for the connection in its app.')}</p>
    </Dialog>
  );
}
