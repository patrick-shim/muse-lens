// What stands around every screen: the menu, the way back and forward, where one is, and the
// search that leads everywhere. On a phone the menu is at the bottom.
import { useEffect, useState, type ReactNode } from 'react';
import { Button, Dialog, Icon, IconButton, Notice, PRODUCT_NAME, Status } from 'muselens-ui';
import logo from '../base/icon.svg';
import { Link } from '../base/link';
import { back, forward, type Place } from '../base/place';
import { say } from '../words/say';
import { Finder } from './finder';
import { isOpen, leadsTo, NAMES, SCREENS, screenOf, viewOf, viewsOf, type ScreenName } from './screens';
import { useFindKey, useSignOut } from './hooks';

/** So many wait for the owner on a screen. */
export type Waiting = Partial<Record<ScreenName, number | undefined>>;
type Standing = { tone: 'ok' | 'warn' | 'bad' | 'off'; words: string };

/** On a phone these have a place of their own, and the others are behind one more. */
const FIRST: readonly ScreenName[] = ['progress', 'gallery', 'profiles', 'computers'];

function Item({ name, current, waiting, onClick }: { name: ScreenName; current: ScreenName; waiting: Waiting; onClick?: () => void }) {
  const { icon, label } = SCREENS[name];
  const many = waiting[name];
  return (
    <Link href={leadsTo(name)} title={label} aria-current={name === current ? 'page' : undefined} {...(onClick && { onClick })}>
      <Icon name={icon} />
      <span>{label}</span>
      {many ? <em>{many}</em> : null}
    </Link>
  );
}

const grouped = (names: readonly ScreenName[]) => {
  const groups = new Map<string, ScreenName[]>();
  for (const name of names) {
    const screen = SCREENS[name];
    const group = 'group' in screen ? screen.group : '';
    groups.set(group, [...(groups.get(group) ?? []), name]);
  }
  return [...groups];
};

function Groups({ names, onClick, ...item }: { names: readonly ScreenName[]; current: ScreenName; waiting: Waiting; onClick?: () => void }) {
  return grouped(names).map(([group, screens]) => (
    <div key={group} className="frame-group">
      {group && <h2>{group}</h2>}
      {screens.map((name) => (
        <Item key={name} name={name} {...item} {...(onClick && { onClick })} />
      ))}
    </div>
  ));
}

function Account({ username, busy, onSignOut }: { username: string | undefined; busy: boolean; onSignOut: () => void }) {
  if (!username) return null;
  return (
    <div className="frame-account">
      <Icon name="user-round" />
      <span title={username}>{username}</span>
      <IconButton icon="log-out" label={say('Sign out')} disabled={busy} onClick={onSignOut} />
    </div>
  );
}

function Trail({ current, view }: { current: ScreenName; view: string | undefined }) {
  return (
    <nav className="frame-trail" aria-label={say('Where you are')}>
      <ol>
        <li>{view ? <Link href={leadsTo(current)}>{SCREENS[current].label}</Link> : <span aria-current="page">{SCREENS[current].label}</span>}</li>
        {view && (
          <li>
            <Icon name="chevron-right" />
            <span aria-current="page">{view}</span>
          </li>
        )}
      </ol>
    </nav>
  );
}

export function Frame({
  place,
  atHome,
  username,
  waiting,
  standing,
  alerts,
  children,
}: {
  place: Place;
  atHome: boolean;
  username: string | undefined;
  waiting: Waiting;
  standing: Standing;
  /** What the owner should see on every screen. */
  alerts: ReactNode;
  children: ReactNode;
}) {
  const [finding, setFinding] = useState(false);
  const [more, setMore] = useState(false);
  useFindKey(() => setFinding(true));
  const { busy, failed, send } = useSignOut();
  const current = screenOf(place.path);
  const view = place.query.has('view') ? viewsOf(current, atHome).find(([name]) => name === viewOf(current, place.query, atHome))?.[1].label : undefined;
  const title = view || SCREENS[current].label;
  useEffect(() => {
    document.title = `${title} · ${PRODUCT_NAME}`;
  }, [title]);
  // One that was opened by its address stays in the menu, also where it cannot be read.
  const names = NAMES.filter((name) => isOpen(name, atHome) || name === current);
  const first = FIRST.filter((name) => names.includes(name));
  const rest = names.filter((name) => !first.includes(name));
  const restWaits = rest.reduce((sum, name) => sum + (waiting[name] ?? 0), 0);
  return (
    <div className="frame">
      <a className="frame-skip" href="#screen">
        {say('Skip to the page')}
      </a>
      <aside className="frame-side">
        <Link className="frame-brand" href={leadsTo('progress')} title={PRODUCT_NAME}>
          <img src={logo} alt="" />
          <b>{PRODUCT_NAME}</b>
        </Link>
        <nav aria-label={say('Menu')}>
          <Groups names={names} current={current} waiting={waiting} />
        </nav>
        <Account username={username} busy={busy} onSignOut={send} />
      </aside>
      <div className="frame-main">
        <header className="frame-bar">
          <div className="frame-steps">
            <IconButton icon="chevron-left" label={say('Back')} disabled={!place.canBack} onClick={back} />
            <IconButton icon="chevron-right" label={say('Forward')} disabled={!place.canForward} onClick={forward} />
          </div>
          <Trail current={current} view={view} />
          <Button className="frame-find" icon="search" aria-label={say('Go to')} aria-haspopup="dialog" onClick={() => setFinding(true)}>
            <span>{say('Go to a page, a setting or a profile')}</span>
            <kbd>/</kbd>
          </Button>
          <div className="frame-standing" title={standing.words}>
            <Status tone={standing.tone}>{standing.words}</Status>
          </div>
        </header>
        <div className="web-alerts">
          {alerts}
          {failed && (
            <Notice tone="bad" title={failed}>
              {say('You are still signed in. Try to sign out again.')}
            </Notice>
          )}
        </div>
        <div id="screen" className="frame-screen" tabIndex={-1}>
          {children}
        </div>
      </div>
      <nav className="frame-tabs" aria-label={say('Menu')}>
        {first.map((name) => (
          <Item key={name} name={name} current={current} waiting={waiting} />
        ))}
        <button type="button" aria-haspopup="dialog" aria-current={rest.includes(current) ? 'page' : undefined} onClick={() => setMore(true)}>
          <Icon name="ellipsis" />
          <span>{say('More')}</span>
          {restWaits ? <em>{restWaits}</em> : null}
        </button>
      </nav>
      <Dialog open={more} title={say('More')} sheet onClose={() => setMore(false)}>
        <nav className="frame-more" aria-label={say('More')}>
          <Groups names={rest} current={current} waiting={waiting} onClick={() => setMore(false)} />
        </nav>
        <Account
          username={username}
          busy={busy}
          onSignOut={() => {
            // What keeps it from working is said on the page behind.
            setMore(false);
            send();
          }}
        />
      </Dialog>
      <Dialog open={finding} title={say('Go to')} onClose={() => setFinding(false)}>
        <Finder atHome={atHome} onDone={() => setFinding(false)} />
      </Dialog>
    </div>
  );
}
