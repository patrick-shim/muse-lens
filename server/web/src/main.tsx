import { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  AppBar,
  Button,
  ButtonLink,
  ManageProfiles,
  Notice,
  Status,
  LANGUAGES,
  requestProblem,
  speak,
  until,
  useNow,
  useProfiles,
  type ProfileFilter,
} from 'muselens-ui';
import 'muselens-ui/font.css';
import 'muselens-ui/styles.css';
import './app.css';
import './gallery/gallery.css';
import './cleanup/cleanup.css';
import './phone/phone.css';
import './computers/computers.css';
import './settings/settings.css';
import logo from './icon.svg';
import { profiles as requests } from './base/api';
import { CleanupScreen } from './cleanup/screen';
import { useComputers } from './computers/data';
import { ComputersScreen, WaitingNotice } from './computers/screen';
import { GalleryScreen } from './gallery/screen';
import { Reached } from './base/reading';
import { useEvents, useMaintenance, useProgress, useRecovery, useSession, useUpdate } from './base/live';
import { MaintenanceNotice, MaintenancePanel } from './progress/maintenance';
import { PhonesPanel } from './phone/panel';
import { ProgressScreen } from './progress/progress';
import { SettingsScreen } from './settings/screen';
import { UpdateNotice } from './progress/update';

const SCREENS = ['progress', 'gallery', 'cleanup', 'profiles', 'computers', 'settings'] as const;
type Screen = (typeof SCREENS)[number];
const screenOf = (path: string): Screen => SCREENS.find((screen) => path === `/app/${screen}`) ?? 'progress';

function App() {
  const [screen, setScreen] = useState(() => screenOf(location.pathname));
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
  // Photos are shown at home only, and the server says whether this address is.
  const atHome = useSession(connection === 'live')?.gallery ?? false;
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

  useEffect(() => {
    const back = () => setScreen(screenOf(location.pathname));
    addEventListener('popstate', back);
    return () => removeEventListener('popstate', back);
  }, []);
  const go = (next: Screen) => {
    if (next !== screen) history.pushState(null, '', `/app/${next}`);
    setScreen(next);
    scrollTo(0, 0);
  };

  const signedOut =
    connection === 'signed_out' ||
    progress.problem?.status === 401 ||
    profiles.problem?.status === 401;
  const unreachable = progress.problem?.code === 'network' || profiles.problem?.code === 'network';
  const lost = !signedOut && (connection === 'lost' || unreachable);
  const failed = progress.problem ?? profiles.problem;

  useRecovery({ failed: failed !== undefined, unreachable, renew, read: [progress.read, readProfiles] });

  return (
    <>
      <AppBar<Screen>
        logo={logo}
        under={<span>서버</span>}
        current={screen}
        onSelect={go}
        items={[
          {
            id: 'progress',
            label: '진행 상황',
            icon: 'activity',
            waiting: data?.problems.length || undefined,
          },
          ...(atHome || screen === 'gallery' ? [{ id: 'gallery', label: '갤러리', icon: 'images' } as const] : []),
          ...(atHome || screen === 'cleanup' ? [{ id: 'cleanup', label: '사진 정리', icon: 'copy-check' } as const] : []),
          { id: 'profiles', label: '프로필', icon: 'users' },
          ...(atHome || screen === 'computers'
            ? [{ id: 'computers', label: '컴퓨터', icon: 'monitor', waiting: computers.facts?.waiting.length || undefined } as const]
            : []),
          ...(atHome || screen === 'settings' ? [{ id: 'settings', label: '설정', icon: 'settings-2' } as const] : []),
        ]}
      >
        <Status tone={signedOut ? 'bad' : lost ? 'warn' : connection === 'live' ? 'ok' : 'off'}>
          {signedOut ? '로그인 필요' : lost ? '다시 연결 중' : connection === 'live' ? '실시간' : '연결 중'}
        </Status>
      </AppBar>
      <div className="web-alerts">
        {signedOut && (
          <Notice
            tone="bad"
            title="로그인이 끝났습니다"
            actions={
              <ButtonLink tone="primary" href={`/login?next=${encodeURIComponent(location.pathname + location.search)}`}>
                다시 로그인
              </ButtonLink>
            }
          >
            다시 로그인하면 이 화면으로 돌아옵니다.
          </Notice>
        )}
        {lost && (
          <Notice
            tone="warn"
            title="서버에 닿지 않습니다"
            actions={
              <Button
                icon="refresh-cw"
                onClick={() => {
                  progress.read();
                  profiles.read();
                }}
              >
                지금 다시 읽기
              </Button>
            }
          >
            계속 다시 연결해 봅니다.
            {progress.readAt &&
              ` 지금 보이는 것은 ${until(progress.readAt, now)}에 받은 내용입니다.`}
          </Notice>
        )}
        {!signedOut && !lost && failed && (
          <Notice tone="bad" title={requestProblem(failed.code).title}>
            잠시 뒤에 다시 읽습니다.
          </Notice>
        )}
        {!signedOut && !lost && <MaintenanceNotice maintenance={maintenance} read={readMaintenance} />}
        {!signedOut && !lost && screen !== 'computers' && <WaitingNotice now={computers} onOpen={() => go('computers')} />}
        {!signedOut && !lost && <UpdateNotice update={update} read={readUpdate} />}
      </div>
      <Reached value={!signedOut && !lost}>
      {screen === 'gallery' ? (
        <GalleryScreen arrived={data?.today.photos_saved} />
      ) : screen === 'cleanup' ? (
        <CleanupScreen />
      ) : screen === 'computers' ? (
        <ComputersScreen now={computers} />
      ) : screen === 'settings' ? (
        <SettingsScreen />
      ) : screen === 'profiles' ? (
        <ManageProfiles
          {...profiles}
          requests={requests}
          running={data?.running}
          now={now}
          search={search}
          onSearch={setSearch}
          filter={filter}
          onFilter={setFilter}
        />
      ) : (
        <ProgressScreen
          progress={data}
          update={update}
          maintenance={maintenance && <MaintenancePanel maintenance={maintenance} read={readMaintenance} />}
          phones={<PhonesPanel now={now} />}
          atHome={atHome}
          now={now}
        />
      )}
      </Reached>
    </>
  );
}

// The page tells which language the server speaks.
const told = LANGUAGES.find((one) => one === document.documentElement.lang);
if (told) speak(told);
createRoot(document.getElementById('root')!).render(<App />);
