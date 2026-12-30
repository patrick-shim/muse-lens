import { useEffect, useRef, useState } from 'react';
import { AppBar, Button, Notice, Status, applyTheme, type NavItem } from '../../../../ui/src';
import { UNREAD } from '../../../../server/generated/situations';
import { mainAction, worries } from '../shared/presentation';
import type { Screen, UnreadFile } from '../shared/view';
import { ask, keysOf, platform, useView } from './parts/bridge';
import { Captions } from './captions/Captions';
import { Collect } from './collect/Collect';
import { Health } from './status/Health';
import { History } from './status/History';
import { MachineTicker } from './parts/Machine';
import { useJoined, useScreen, useSeen } from './parts/hooks';
import { logo } from './parts/logo';
import { Profiles } from './profiles/Profiles';
import { Settings } from './settings/Settings';
import { Version, VersionLine } from './parts/Version';

/** In the menu like the screens of the app, though the server has it and it opens in its own window. */
const GALLERY = 'gallery';
type Place = Screen | typeof GALLERY;
const MENU: readonly NavItem<Place>[] = [
  { id: 'collect', label: '수집', icon: 'images' },
  { id: 'captions', label: '캡션', icon: 'sparkles' },
  { id: 'profiles', label: '프로필', icon: 'users' },
  { id: GALLERY, label: '갤러리', icon: 'grid-2x2' },
  { id: 'health', label: '상태', icon: 'activity' },
  { id: 'history', label: '기록', icon: 'history' },
  { id: 'settings', label: '설정', icon: 'settings-2' },
];
/** Each keeps its number wherever it stands in the menu. */
const KEYS: Readonly<Record<string, Place>> = { '1': 'collect', '2': 'captions', '3': 'profiles', '4': 'health', '5': 'history', '6': 'settings', '7': GALLERY };
const keyOf = (id: Place) => keysOf(Object.keys(KEYS).find((key) => KEYS[key] === id)!);

const LINK = {
  connected: ['ok', '서버와 연결됨'],
  checking: ['off', '서버 확인 중'],
  problem: ['warn', '서버에 닿지 않음'],
  unread: ['warn', '서버 답을 읽지 못함'],
  needs_code: ['warn', '연결 전'],
} as const;

export function App() {
  const view = useView();
  const { screen, adding, go } = useScreen();
  const open = (place: Place) => (place === GALLERY ? ask({ type: 'server-screen', screen: GALLERY }) : go(place));
  useSeen();
  useJoined(view, () => screen === 'settings' && go('collect'));
  // An answer belongs to the screen where it was asked for.
  const answered = useRef(false);
  // Except a changed setting, or a slip of the hand would go unseen.
  answered.current = view?.said !== undefined && !view.undo;
  useEffect(() => {
    if (answered.current) ask({ type: 'dismiss' });
    // Another screen begins at its top.
    window.scrollTo(0, 0);
  }, [screen]);
  const theme = view?.settings.theme;
  useEffect(() => {
    if (theme) applyTheme(theme);
  }, [theme]);
  useEffect(() => {
    const press = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey || event.repeat || !view) return;
      const main = mainAction(view);
      const target = event.key === ',' ? 'settings' : KEYS[event.key];
      if (target) open(target);
      else if (event.key === 'Enter' && main && !main.off) ask(main.command);
      else if (event.key === '.' && main?.icon === 'pause' && !main.off) ask(main.command);
      else return;
      event.preventDefault();
    };
    window.addEventListener('keydown', press);
    return () => window.removeEventListener('keydown', press);
  }, [view]);
  if (!view) return <Starting />;
  const system = platform();
  const wrong = worries(view.health);
  const items = MENU.map((item) => ({ ...item, keys: keyOf(item.id), ...(wrong && item.id === 'health' ? { waiting: wrong } : {}) }));
  return (
    <>
      <AppBar
        logo={logo}
        under={<Version view={view} />}
        items={items}
        current={screen}
        onSelect={open}
        {...(system === 'linux' ? {} : { window: system })}
      >
        <button className="link-state" title="연결 설정 열기" {...(screen === 'settings' ? { 'aria-current': 'page' as const } : {})} onClick={() => go('settings')}>
          <Status tone={LINK[view.engine.connection][0]}>{LINK[view.engine.connection][1]}</Status>
          <VersionLine view={view} />
        </button>
      </AppBar>
      {view.settings.ticker && <MachineTicker view={view} />}
      {view.said && (
        <div className="said">
          <Notice
            icon="images"
            title={view.said}
            actions={
              <>
                {view.undo && <Button onClick={() => ask(view.undo!.command)}>되돌리기</Button>}
                <Button onClick={() => ask({ type: 'dismiss' })}>닫기</Button>
              </>
            }
          />
        </div>
      )}
      {view.unread && <Unread files={view.unread} />}
      {screen === 'collect' && (
        <Collect view={view} go={go} />
      )}
      {screen === 'captions' && <Captions captions={view.engine.captions} setup={view.engine.captionSetup} offers={view.engine.captionOffers} connected={view.engine.connection === 'connected'} />}
      {screen === 'profiles' && <Profiles view={view} adding={adding} onCollect={() => go('collect')} onSettings={() => go('settings')} />}
      {screen === 'health' && <Health view={view} go={go} />}
      {screen === 'history' && <History view={view} />}
      {screen === 'settings' && <Settings view={view} onCollect={() => go('collect')} />}
    </>
  );
}

/** Files of the app that could not be read, and what it started from. One answer is for all of them. */
function Unread({ files }: { files: readonly UnreadFile[] }) {
  const said = files.map(({ name, aside }) => ({ ...UNREAD[name]!, name, aside }));
  return (
    <div className="said">
      <Notice
        tone="warn"
        icon="hard-drive"
        title={said.length === 1 ? said[0]!.title : `앱의 파일 ${said.length}개를 읽지 못했습니다`}
        actions={<Button onClick={() => ask({ type: 'files-seen' })}>확인했습니다</Button>}
      >
        {said.map(({ name, title, doing, youCan, aside }) => (
          <span key={name} className="unread">
            {said.length > 1 && <b>{title}. </b>}
            {doing} {youCan} {aside && `읽지 못한 파일은 지우지 않고 앱 데이터 폴더에 '${aside}' 이름으로 남겨 두었습니다.`}
          </span>
        ))}
      </Notice>
    </div>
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
      {platform() === 'mac' && (
        <p className="sui-muted">
          Mac이 암호를 물으면 Mac의 로그인 암호를 넣고 허용을 눌러 주세요. 이전 버전의 인스타그램 로그인을 옮기는 데 한 번만 필요합니다.
        </p>
      )}
    </main>
  );
}
