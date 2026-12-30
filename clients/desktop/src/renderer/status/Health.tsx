import { Button, Empty, HealthPanel, Page, PageHead, Panel, ProblemNotice, ProblemPanel, Status, ago, count, situation, useNow } from '../../../../../ui/src';
import { ask } from '../parts/bridge';
import { useCommand } from '../parts/hooks';
import type { AppView, CaptionComputer, EngineView, Screen } from '../../shared/view';
import { say } from '../../shared/words/say';

const TONES: Record<CaptionComputer['state'], 'ok' | 'warn' | 'off'> = { using: 'ok', ready: 'ok', away: 'warn', left_out: 'off', unknown: 'off' };

/** Makes one file with the state and the records, and shows it in its folder. */
function Report() {
  const { busy, run } = useCommand();
  return (
    <Button icon="list-checks" disabled={busy} title={say('Checks the app, the server, the caption computers and recent errors, and keeps the result in one file. It has no passwords or photos in it and is saved only on this computer.')} onClick={() => run({ type: 'report' })}>
      {say('Make a diagnostic report')}
    </Button>
  );
}

/** Why nothing is known of the server yet, and what helps. */
function NotYet({ engine: { connection, trouble }, behind, go }: { engine: EngineView; /** The server is too old to tell. */ behind: boolean; go: (screen: Screen) => void }) {
  if (connection === 'needs_code')
    return (
      <Empty icon="server" title={say('Not connected to the server yet')}>
        <p>{say('Once it is connected, the state of the server and its storage appears here.')}</p>
        <Button tone="primary" onClick={() => go('settings')}>
          {say('Connect')}
        </Button>
      </Empty>
    );
  if (connection === 'problem' || connection === 'unread') {
    const { title, doing, youCan } = situation(trouble ?? 'server_lost');
    return (
      <Empty icon="server" title={title}>
        <p>{[doing, youCan].filter(Boolean).join(' ')}</p>
        <Button onClick={() => ask({ type: 'check-connection' })}>{say('Check again')}</Button>
      </Empty>
    );
  }
  if (behind)
    return (
      <Empty icon="activity" title={say('This server cannot tell its state')}>
        <p>{say('It appears here once the server is updated.')}</p>
      </Empty>
    );
  return <Empty icon="activity" title={connection === 'connected' ? say('Asking for the state of the server') : say('Connecting to the server')} />;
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
      <PageHead title={say('Status')} lead={health?.at ? say('State of the server, checked {ago}.', { ago: ago(new Date(health.at), now) }) : say('Shows whether the server and its storage work well.')}>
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
        <Panel title={say('Computers that write captions: {count}', { count: count(computers.length) })} action={<Button onClick={() => go('captions')}>{say('Go to Captions')}</Button>}>
          <ul className="sui-problems" aria-label={say('Computers that write captions')}>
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
