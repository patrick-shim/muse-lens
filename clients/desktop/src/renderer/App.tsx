import { useEffect, useRef, useState } from 'react';
import { AppBar, Button, Notice, Status, applyTheme, type NavItem } from '../../../../ui/src';
import { mainAction } from '../shared/presentation';
import type { Screen } from '../shared/view';
import { ask, bridge, useView } from './bridge';
import { Captions } from './Captions';
import { Collect } from './Collect';
import { History } from './History';
import { MachineTicker } from './Machine';
import { logo } from './logo';
import { Profiles } from './Profiles';
import { Settings } from './Settings';
import { Version } from './Version';

const SCREENS: readonly NavItem<Screen>[] = [
  { id: 'collect', label: '수집', icon: 'images' },
  { id: 'captions', label: '캡션', icon: 'sparkles' },
  { id: 'profiles', label: '프로필', icon: 'users' },
  { id: 'history', label: '기록', icon: 'history' },
  { id: 'settings', label: '설정', icon: 'settings-2' },
];

const LINK = {
  connected: ['ok', '서버와 연결됨'],
  checking: ['off', '서버 확인 중'],
  problem: ['warn', '서버에 닿지 않음'],
  unread: ['warn', '서버 답을 읽지 못함'],
  needs_code: ['warn', '연결 전'],
} as const;

export function App() {
  const view = useView();
  const [screen, setScreen] = useState<Screen>('collect');
  useEffect(() => bridge().onScreen(setScreen), []);
  useEffect(() => bridge().onSeen((seen) => document.documentElement.toggleAttribute('data-unseen', !seen)), []);
  // An answer belongs to the screen where it was asked for.
  const answered = useRef(false);
  answered.current = view?.said !== undefined;
  useEffect(() => {
    if (answered.current) ask({ type: 'dismiss' });
  }, [screen]);
  const theme = view?.settings.theme;
  useEffect(() => {
    if (theme) applyTheme(theme);
  }, [theme]);
  useEffect(() => {
    const press = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey || event.repeat || !view) return;
      const main = mainAction(view);
      const target = { '1': 'collect', '2': 'captions', '3': 'profiles', '4': 'history', '5': 'settings', ',': 'settings' }[event.key] as Screen | undefined;
      if (target) setScreen(target);
      else if (event.key === 'Enter' && main && !main.off) ask(main.command);
      else if (event.key === '.' && main?.icon === 'pause' && !main.off) ask(main.command);
      else return;
      event.preventDefault();
    };
    window.addEventListener('keydown', press);
    return () => window.removeEventListener('keydown', press);
  }, [view]);
  if (!view) return <Starting />;
  const platform = bridge().platform;
  return (
    <>
      <AppBar
        logo={logo}
        under={<Version view={view} />}
        items={SCREENS}
        current={screen}
        onSelect={setScreen}
        {...(platform === 'linux' ? {} : { window: platform })}
      >
        <button className="link-state" title="연결 설정 열기" onClick={() => setScreen('settings')}>
          <Status tone={LINK[view.engine.connection][0]}>{LINK[view.engine.connection][1]}</Status>
        </button>
      </AppBar>
      {view.settings.ticker && <MachineTicker view={view} />}
      {view.said && (
        <div className="said">
          <Notice icon="images" title={view.said} actions={<Button onClick={() => ask({ type: 'dismiss' })}>닫기</Button>} />
        </div>
      )}
      {screen === 'collect' && (
        <Collect view={view} go={setScreen} />
      )}
      {screen === 'captions' && <Captions captions={view.engine.captions} setup={view.engine.captionSetup} connected={view.engine.connection === 'connected'} />}
      {screen === 'profiles' && <Profiles view={view} onSettings={() => setScreen('settings')} />}
      {screen === 'history' && <History view={view} />}
      {screen === 'settings' && <Settings view={view} onCollect={() => setScreen('collect')} />}
    </>
  );
}

/** Quick starts show nothing of it. */
function Starting() {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setSlow(true), 400);
    return () => clearTimeout(timer);
  }, []);
  if (!slow) return null;
  return (
    <main className="starting" role="status">
      <h1>준비하고 있습니다</h1>
      {bridge().platform === 'mac' && (
        <p className="sui-muted">
          Mac이 암호를 물으면 Mac의 로그인 암호를 넣고 허용을 눌러 주세요. 이전 버전의 인스타그램 로그인을 옮기는 데 한 번만 필요합니다.
        </p>
      )}
    </main>
  );
}
