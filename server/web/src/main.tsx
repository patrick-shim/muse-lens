import { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  AppBar,
  Button,
  ManageProfiles,
  Notice,
  Status,
  requestProblem,
  until,
  useProfiles,
  type ProfileFilter,
} from 'muselens-ui';
import 'muselens-ui/font.css';
import 'muselens-ui/styles.css';
import './app.css';
import logo from './icon.svg';
import { profiles as requests } from './api';
import { useEvents, useProgress, useUpdate } from './live';
import { ProgressScreen } from './progress';
import { UpdateNotice } from './update';

type Screen = 'progress' | 'profiles';
const screenOf = (path: string): Screen => (path === '/app/profiles' ? 'profiles' : 'progress');

/** Times such as "5분 전" move on without any event. */
function useNow(every = 30_000) {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const timer = setInterval(() => setNow(new Date()), every);
    return () => clearInterval(timer);
  }, [every]);
  return now;
}

function App() {
  const [screen, setScreen] = useState(() => screenOf(location.pathname));
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState<ProfileFilter>('');
  const progress = useProgress();
  const profiles = useProfiles(requests, search, filter);
  const { update, read: readUpdate } = useUpdate();
  const connection = useEvents((kind) => {
    if (kind === 'all') readUpdate();
    if (kind !== 'progress') profiles.read();
    if (kind !== 'profile') progress.read();
  });
  useNow();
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
          { id: 'profiles', label: '프로필', icon: 'users' },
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
              <a className="sui-button" data-tone="primary" href={`/login?next=${location.pathname}`}>
                다시 로그인
              </a>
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
        {!signedOut && !lost && <UpdateNotice update={update} read={readUpdate} />}
      </div>
      {screen === 'profiles' ? (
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
        <ProgressScreen progress={data} update={update} now={now} />
      )}
    </>
  );
}

createRoot(document.getElementById('root')!).render(<App />);
