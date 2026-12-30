import { useState, type ReactNode } from 'react';
import { Button, Dialog, Icon, Notice, Panel, SettingRow, Status } from '../../../../../ui/src';
import type { AppView } from '../../shared/view';
import { ask } from '../parts/bridge';
import { Enroll } from './Enroll';
import { Leaving, OwnName } from './OwnComputer';
import { VersionFacts } from '../parts/Version';
import { inEachLanguage } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

const CONNECTION = inEachLanguage(() => ({
  connected: ['ok', say('Connected')],
  checking: ['off', say('Checking')],
  problem: ['warn', say('Cannot be reached')],
  unread: ['warn', say('Answer not readable')],
  needs_code: ['warn', say('Not connected')],
} as const));

type Shown = { view: AppView; open: boolean; onClose: () => void };

/** What this app is connected with, each with what can be done about it. */
export function Connections({ view, onCollect }: { view: AppView; /** The sign-in is on the collect screen. */ onCollect: () => void }) {
  const [open, setOpen] = useState<'server' | 'instagram' | 'update'>();
  const close = () => setOpen(undefined);
  const [tone, words] = CONNECTION[view.engine.connection];
  return (
    <Panel title={say('Connection and version')}>
      <LinkRow title={say('Server')} onClick={() => setOpen('server')}>
        <Status tone={tone}>{words}</Status>
      </LinkRow>
      <LinkRow title={say('Instagram')} onClick={() => setOpen('instagram')}>
        {view.signedIn === undefined ? <span>{say('Checking')}</span> : <Status tone={view.signedIn ? 'ok' : 'warn'}>{view.signedIn ? say('Signed in') : say('Sign in needed')}</Status>}
      </LinkRow>
      <LinkRow title={say('Version and updates')} onClick={() => setOpen('update')}>
        <span>{view.update?.title ?? say('You are using version {version}', { version: view.version })}</span>
      </LinkRow>
      <Server view={view} open={open === 'server'} onClose={close} />
      <Instagram view={view} open={open === 'instagram'} onClose={close} onCollect={onCollect} />
      <Dialog open={open === 'update'} title={say('Version and updates')} onClose={close}>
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
      title={say('Server')}
      onClose={() => {
        onClose();
        setMoving(false);
      }}
    >
      {engine.joining.needed || moving ? (
        <Enroll joining={engine.joining} />
      ) : (
        <>
          <SettingRow title={say('State')}>
            <Status tone={tone}>{words}</Status>
          </SettingRow>
          {engine.joining.problem && (
            <Notice tone="warn" title={say('The connection you asked for did not work')}>
              {say('{problem} The current connection stays as it is.', { problem: engine.joining.problem })}
            </Notice>
          )}
          <p className="sui-muted">{say('The server manages the profiles and saves the collected photos.')}</p>
          <Button icon="refresh-cw" disabled={engine.connection === 'checking'} onClick={() => ask({ type: 'check-connection' })}>
            {say('Check again')}
          </Button>
          {view.serverCan?.includes('name_computer') && <OwnName key={view.engine.joining.computer} name={view.engine.joining.computer} />}
          <SettingRow title={say('Change the address of the server')} note={say('For when the address of the server has changed or you use another server. The same server continues right away without being accepted again, and the current connection stays until the new one works.')}>
            <Button disabled={view.run.state === 'working'} onClick={() => setMoving(true)}>
              {say('Change')}
            </Button>
          </SettingRow>
          {view.serverCan?.includes('leave_server') && <Leaving view={view} />}
          {view.run.state === 'working' && <p className="sui-small sui-muted">{say('This cannot be changed while collecting. Pause first.')}</p>}
        </>
      )}
    </Dialog>
  );
}

function Instagram({ view, open, onClose, onCollect }: Shown & { onCollect: () => void }) {
  return (
    <Dialog open={open} title={say('Instagram')} onClose={onClose}>
      <p className="sui-muted">{say('Photos are viewed while signed in with your own account. The login is only on this computer.')}</p>
      <SettingRow title={view.signedIn ? say('Sign in with another account') : say('Sign in')} note={view.signedIn ? say('Signs out of the current account and opens the login page.') : say('Opens the login page.')}>
        <Button
          icon="user-round"
          disabled={view.run.state === 'working' || view.run.state === 'waiting'}
          onClick={() => {
            ask({ type: 'switch-account' });
            onClose();
            onCollect();
          }}
        >
          {view.signedIn ? say('Change account') : say('Go to sign in')}
        </Button>
      </SettingRow>
      <SettingRow title={say('Open the Instagram page yourself')} note={say('When Instagram asks something, you click and type yourself. If it is collecting, it pauses and then continues.')}>
        <Button
          icon="hand"
          disabled={view.engine.byHand !== undefined}
          onClick={() => {
            ask({ type: 'open-instagram' });
            onClose();
            onCollect();
          }}
        >
          {say('Open')}
        </Button>
      </SettingRow>
      {(view.run.state === 'working' || view.run.state === 'waiting') && <p className="sui-small sui-muted">{say('The account cannot be changed while collecting. Pause first.')}</p>}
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
