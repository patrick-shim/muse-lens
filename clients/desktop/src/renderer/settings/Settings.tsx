import { useLayoutEffect, useState } from 'react';
import { Button, PaceSettings, PageHead, Panel, ProblemNotice, Segmented, SettingRow, Switch, situation } from '../../../../../ui/src';
import { MINUTES, type AppView } from '../../shared/view';
import { paceCommands } from '../../shared/presentation';
import { ask, platform } from '../parts/bridge';
import { Connections } from '../connecting/Connections';
import { DroppedPhotos } from './DroppedPhotos';
import { Enroll } from '../connecting/Enroll';
import { useEscape } from '../parts/hooks';
import { PhotoChoice } from './PhotoChoice';
import { PhotoLine } from './PhotoLine';
import { settingWords } from '../../../../../ui/src/words/app-settings';
import { LANGUAGES, nameOf } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

export function Settings({ view, onCollect }: { view: AppView; /** The sign-in is on the collect screen. */ onCollect: () => void }) {
  const { engine, choice, trial } = view;
  const [page, setPage] = useState<'line' | 'dropped'>();
  // Another page begins at its top, however far down its button was.
  useLayoutEffect(() => {
    window.scrollTo(0, 0);
  }, [page]);
  const back = () => setPage(undefined);
  useEscape(page !== undefined, back);
  if (page === 'line' && choice) return <PhotoLine choice={choice} trial={trial} onBack={back} />;
  if (page === 'dropped') return <DroppedPhotos profiles={view.directory} found={view.dropped ?? 0} now={engine.photos.counts.noPerson} onBack={back} />;
  return (
    <main className="settings-page" data-screen="">
      <PageHead title={say('Settings')} lead={say('Everything works well without any changes here.')} />
      {view.mismatch && <ProblemNotice words={situation(view.mismatch)} />}
      {engine.joining.needed && (
        <Panel title={say('Connection to the server')}>
          <Enroll joining={engine.joining} />
        </Panel>
      )}
      <div className="settings-pair">
        <Collecting view={view} />
        <Connections view={view} onCollect={onCollect} />
      </div>
      {choice && <PhotoChoice view={choice} dropped={view.dropped ?? 0} onDraw={() => setPage('line')} onDropped={() => setPage('dropped')} />}
      <div className="settings-pair">
        <Looks view={view} />
        <Kept view={view} />
      </div>
    </main>
  );
}

function Collecting({ view: { speed, settings } }: { view: AppView }) {
  return (
    <Panel title={say('Collection')}>
      {speed && <PaceSettings pace={speed} busy={speed.busy} onChange={(change) => paceCommands(change).forEach(ask)} />}
      <SettingRow title={platform() === 'windows' ? say('Continue collecting when the PC starts') : say('Continue collecting when the Mac starts')} note={say('The app starts by itself and continues with the collection it was at. A paused collection stays paused.')}>
        <Switch label={say('Continue collecting after a start')} checked={settings.autoResume} onChange={(on) => ask({ type: 'auto-resume', on })} />
      </SettingRow>
      <SettingRow title={say('Notify when collecting has ended')}>
        <Switch label={say('Notify when collecting has ended')} checked={settings.notify} onChange={(on) => ask({ type: 'notify', on })} />
      </SettingRow>
    </Panel>
  );
}

function Looks({ view: { settings } }: { view: AppView }) {
  return (
    <Panel title={say('Window and look')}>
      <SettingRow title={say('Appearance')}>
        <Segmented
          label={say('Appearance')}
          value={settings.theme}
          onChange={(theme) => ask({ type: 'theme', theme })}
          options={[
            { value: 'system', label: say('System') },
            { value: 'light', label: say('Light') },
            { value: 'dark', label: say('Dark') },
          ]}
        />
      </SettingRow>
      <SettingRow title={settingWords('language')}>
        <Segmented label={settingWords('language')} value={settings.language} onChange={(language) => ask({ type: 'language', language })} options={LANGUAGES.map((value) => ({ value, label: nameOf(value) }))} />
      </SettingRow>
      <SettingRow title={say('Start minimized')} note={say('The window does not come up by itself when the app starts or changes to a new version.')}>
        <Switch label={say('Start minimized')} checked={settings.startMinimized} onChange={(on) => ask({ type: 'start-minimized', on })} />
      </SettingRow>
      <SettingRow title={say('Minimize the window when it is not used')} note={say('Only the window goes down, and collecting continues.')}>
        <Segmented label={say('Minimize the window when it is not used')} value={String(settings.autoMinimize)} onChange={(value) => ask({ type: 'auto-minimize', minutes: MINUTES.find((m) => String(m) === value)! })} options={MINUTES.map((m) => ({ value: String(m), label: m ? say('{minutes} min', { minutes: m }) : say('Never') }))} />
      </SettingRow>
      <SettingRow title={say('Show the instruments below the menu')}>
        <Switch label={say('Show the instruments below the menu')} checked={settings.ticker} onChange={(on) => ask({ type: 'ticker', on })} />
      </SettingRow>
    </Panel>
  );
}

function Kept({ view: { settings } }: { view: AppView }) {
  return (
    <Panel title={say('Photos and records')}>
      <SettingRow title={say('Saved photos')} note={say('Opens the gallery of the server.')}>
        <Button icon="external-link" onClick={() => ask({ type: 'server-screen', screen: 'gallery' })}>
          {say('Open the gallery')}
        </Button>
      </SettingRow>
      <SettingRow title={say('Server screens')} note={say('Progress, photo cleanup, connected computers and the settings of the server.')}>
        <Button icon="external-link" onClick={() => ask({ type: 'server-screen', screen: 'progress' })}>
          {say('Open the server screens')}
        </Button>
      </SettingRow>
      <SettingRow title={say('Keep detailed logs')} note={say('Turn this on only to find the cause of a problem. It counts from the next collection on.')}>
        <Switch label={say('Keep detailed logs')} checked={settings.detailedTracing} onChange={(on) => ask({ type: 'detailed-tracing', on })} />
      </SettingRow>
    </Panel>
  );
}
