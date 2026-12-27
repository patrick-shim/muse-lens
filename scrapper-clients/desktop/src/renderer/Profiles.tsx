import { useEffect, useState } from 'react';
import {
  Button,
  ManageProfiles,
  Notice,
  profileRequests,
  requestProblem,
  useProfiles,
  type ProfileFilter,
} from '../../../../scrapper-ui/src';
import type { AppView } from '../shared/view';
import { bridge } from './bridge';

const requests = profileRequests((method, path, body) =>
  bridge().profiles({ method, path, ...(body ? { body: body as Record<string, unknown> } : {}) }),
);

/** The same screen as on the server, reached with the key of this computer. */
export function Profiles({ view, onSettings }: { view: AppView; onSettings: () => void }) {
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState<ProfileFilter>('');
  const profiles = useProfiles(requests, search, filter);
  const { read, problem } = profiles;
  const known = view.directory && JSON.stringify(view.directory);
  useEffect(() => read(true), [known, view.serverReachable, read]);
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    // Another computer or the phone may have changed something too.
    const timer = setInterval(() => {
      setNow(new Date());
      read();
    }, 30_000);
    return () => clearInterval(timer);
  }, [read]);
  const words = problem && requestProblem(problem.code);
  const settings = problem?.code === 'app_not_connected' || problem?.code === 'app_refused';
  return (
    <>
      {words && (
        <div className="said">
          <Notice
            tone={words.tone}
            title={words.title}
            actions={
              settings ? (
                <Button icon="settings-2" onClick={onSettings}>
                  설정 열기
                </Button>
              ) : (
                <Button icon="refresh-cw" onClick={() => read(true)}>
                  다시 읽기
                </Button>
              )
            }
          >
            {problem.code === 'network'
              ? '집 네트워크나 VPN에 연결돼 있는지 확인해 주세요. 연결되면 저절로 다시 읽습니다.'
              : problem.code === 'server_too_old'
                ? `${words.doing} ${words.youCan}`
                : words.youCan}
          </Notice>
        </div>
      )}
      <ManageProfiles
        {...profiles}
        requests={requests}
        {...(view.faces ? { pictures: view.faces } : {})}
        now={now}
        search={search}
        onSearch={setSearch}
        filter={filter}
        onFilter={setFilter}
      />
    </>
  );
}
