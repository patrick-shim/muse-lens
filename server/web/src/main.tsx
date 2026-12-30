import { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Button, ButtonLink, LANGUAGES, Notice, requestProblem, speak, until, useNow, useProfiles, type ProfileFilter } from 'muselens-ui';
import 'muselens-ui/font.css';
import 'muselens-ui/styles.css';
import './app.css';
import './frame/frame.css';
import './gallery/gallery.css';
import './cleanup/cleanup.css';
import './phone/phone.css';
import './computers/computers.css';
import './settings/settings.css';
import { profiles as requests } from './base/api';
import { GoButton } from './base/link';
import { useEvents, useMaintenance, useProgress, useRecovery, useSession, useUpdate } from './base/live';
import { usePlace } from './base/place';
import { Reached } from './base/reading';
import { CleanupScreen } from './cleanup/screen';
import { CollectionsScreen } from './collections/screen';
import { useComputers } from './computers/data';
import { ComputersScreen, WaitingNotice } from './computers/screen';
import { Frame } from './frame/frame';
import { isOpen, leadsTo, screenOf } from './frame/screens';
import { GalleryScreen } from './gallery/screen';
import { ProfilesScreen } from './profiles/screen';
import { MaintenanceNotice, MaintenancePanel } from './progress/maintenance';
import { ProgressScreen } from './progress/progress';
import { UpdateNotice, VersionPanel } from './progress/update';
import { ServerScreen } from './server/screen';
import { SettingsScreen } from './settings/screen';
import { say } from './words/say';

// The server says in which language the page is.
speak(document.documentElement.lang === 'en' ? 'en' : 'ko');

function App() {
  const place = usePlace();
  const screen = screenOf(place.path);
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState<ProfileFilter>('');
  const progress = useProgress();
  const profiles = useProfiles(requests, search, filter);
  const { update, read: readUpdate } = useUpdate();
  const { maintenance, read: readMaintenance } = useMaintenance();
  const { connection, renew } = useEvents((kind) => {
    if (kind === 'all') {
      readUpdate();
      readMaintenance();
    }
    if (kind !== 'progress') profiles.read();
    if (kind !== 'profile') progress.read();
  });
  // Photos and settings are shown at home only, and the server says whether this address is.
  const session = useSession(connection === 'live');
  const atHome = session?.gallery ?? false;
  const computers = useComputers(atHome, screen === 'computers');
  useNow(30_000);
  const now = new Date();

  // Work of a profile is part of progress events, so read the list again when jobs move.
  const data = progress.progress;
  const jobs = data
    ? JSON.stringify([
        data.running.map((job) => job.job_id),
        data.waiting.map((job) => [job.job_id, job.reason]),
        data.waiting_total,
        data.today.profiles_finished,
      ])
    : '';
  const readProfiles = profiles.read;
  useEffect(() => {
    if (jobs) readProfiles();
  }, [jobs, readProfiles]);

  const signedOut = connection === 'signed_out' || progress.problem?.status === 401 || profiles.problem?.status === 401;
  const unreachable = progress.problem?.code === 'network' || profiles.problem?.code === 'network';
  const lost = !signedOut && (connection === 'lost' || unreachable);
  const failed = progress.problem ?? profiles.problem;
  const reached = !signedOut && !lost;

  useRecovery({ failed: failed !== undefined, unreachable, renew, read: [progress.read, readProfiles] });

  const alerts = (
    <>
      {signedOut && (
        <Notice
          tone="bad"
          title={say('You are signed out')}
          actions={
            <ButtonLink tone="primary" href={`/login?next=${encodeURIComponent(place.address)}`}>
              {say('Sign in again')}
            </ButtonLink>
          }
        >
          {say('You come back to this page afterwards.')}
        </Notice>
      )}
      {lost && (
        <Notice
          tone="warn"
          title={say('The server cannot be reached')}
          actions={
            <Button
              icon="refresh-cw"
              onClick={() => {
                progress.read();
                profiles.read();
              }}
            >
              {say('Read again now')}
            </Button>
          }
        >
          {say('It keeps trying to connect.')}
          {progress.readAt && ` ${say('What you see was received {when}.', { when: until(progress.readAt, now) })}`}
        </Notice>
      )}
      {reached && failed && (
        <Notice tone="bad" title={requestProblem(failed.code).title}>
          {say('It is read again in a moment.')}
        </Notice>
      )}
      {reached && <MaintenanceNotice maintenance={maintenance} read={readMaintenance} />}
      {reached && screen !== 'computers' && <WaitingNotice now={computers} />}
      {reached && <UpdateNotice update={update} read={readUpdate} />}
    </>
  );
  const shown = {
    progress: () => <ProgressScreen progress={data} atHome={atHome} now={now} />,
    gallery: () => <GalleryScreen arrived={data?.today.photos_saved} />,
    cleanup: () => <CleanupScreen place={place} />,
    profiles: () => (
      <ProfilesScreen {...profiles} place={place} atHome={atHome} running={data?.running} now={now} search={search} onSearch={setSearch} filter={filter} onFilter={setFilter} />
    ),
    collections: () => <CollectionsScreen place={place} moved={jobs} />,
    computers: () => <ComputersScreen now={computers} />,
    server: () => (
      <ServerScreen
        place={place}
        atHome={atHome}
        progress={data}
        version={update && <VersionPanel update={update} now={now} />}
        maintenance={maintenance && <MaintenancePanel maintenance={maintenance} read={readMaintenance} />}
        now={now}
      />
    ),
    settings: () => <SettingsScreen place={place} atHome={atHome} now={now} />,
  };
  // Until the server has said it, nothing is claimed.
  const closed = session !== undefined && !isOpen(screen, atHome);
  return (
    <Frame
      place={place}
      atHome={atHome}
      username={session?.username}
      waiting={{ progress: data?.problems.length, computers: computers.facts?.waiting.length }}
      standing={
        signedOut
          ? { tone: 'bad', words: say('Signed out') }
          : lost
            ? { tone: 'warn', words: say('Connecting again') }
            : connection === 'live'
              ? { tone: 'ok', words: say('Live') }
              : { tone: 'off', words: say('Connecting') }
      }
      alerts={alerts}
    >
      <Reached value={reached}>
        {closed ? (
          <div className="web-closed">
            <Notice tone="warn" title={say('This page opens at home only')} actions={<GoButton href={leadsTo('progress')}>{say('To the overview')}</GoButton>}>
              {say('Open it at the address that the server has in your own network.')}
            </Notice>
          </div>
        ) : (
          shown[screen]()
        )}
      </Reached>
    </Frame>
  );
}

// The page tells which language the server speaks.
const told = LANGUAGES.find((one) => one === document.documentElement.lang);
if (told) speak(told);
createRoot(document.getElementById('root')!).render(<App />);
