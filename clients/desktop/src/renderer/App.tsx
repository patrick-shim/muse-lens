import { useEffect, useRef, useState } from 'react';
import { AppBar, Button, Notice, Status, applyTheme, type NavItem } from '../../../../ui/src';
import { developingNote } from '../../../../ui/src/words/pace-words';
import { UNREAD } from '../../../../ui/src/words/situations';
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
import { inEachLanguage, speak } from '../../../../ui/src/words/language';
import { say } from '../shared/words/say';

/** In the menu like the screens of the app, though the server has it and it opens in its own window. */
const GALLERY = 'gallery';
type Place = Screen | typeof GALLERY;
const MENU = inEachLanguage((): readonly NavItem<Place>[] => [
  { id: 'collect', label: say('Collection'), icon: 'images' },
  { id: 'captions', label: say('Captions'), icon: 'sparkles' },
  { id: 'profiles', label: say('Profiles'), icon: 'users' },
  { id: GALLERY, label: say('Gallery'), icon: 'grid-2x2' },
  { id: 'health', label: say('Status'), icon: 'activity' },
  { id: 'history', label: say('History'), icon: 'history' },
  { id: 'settings', label: say('Settings'), icon: 'settings-2' },
]);
/** Each keeps its number wherever it stands in the menu. */
const KEYS: Readonly<Record<string, Place>> = { '1': 'collect', '2': 'captions', '3': 'profiles', '4': 'health', '5': 'history', '6': 'settings', '7': GALLERY };
const keyOf = (id: Place) => keysOf(Object.keys(KEYS).find((key) => KEYS[key] === id)!);

const LINK = inEachLanguage(() => ({
  connected: ['ok', say('Connected to server')],
  checking: ['off', say('Checking the server')],
  problem: ['warn', say('Server not reached')],
  unread: ['warn', say('Answer of the server not readable')],
  needs_code: ['warn', say('Not connected yet')],
} as const));

export function App() {
  const view = useView();
  const language = view?.settings.language;
  // Before anything below it is drawn, as all of its words are made there.
  if (language) speak(language);
  useEffect(() => {
    if (language) document.documentElement.lang = language;
  }, [language]);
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
  const developing = view.speed && developingNote(view.speed);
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
        <button className="link-state" title={say('Open the connection settings')} {...(screen === 'settings' ? { 'aria-current': 'page' as const } : {})} onClick={() => go('settings')}>
          <Status tone={LINK[view.engine.connection][0]}>{LINK[view.engine.connection][1]}</Status>
          <VersionLine view={view} />
        </button>
      </AppBar>
      {view.settings.ticker && <MachineTicker view={view} />}
      {developing && (
        <div className="said">
          <Notice tone="warn" icon="clock" title={say('Developer mode')}>
            {developing}
          </Notice>
        </div>
      )}
      {view.said && (
        <div className="said">
          <Notice
            icon="images"
            title={view.said}
            actions={
              <>
                {view.undo && <Button onClick={() => ask(view.undo!.command)}>{say('Undo')}</Button>}
                <Button onClick={() => ask({ type: 'dismiss' })}>{say('Close')}</Button>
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
        title={said.length === 1 ? said[0]!.title : say('{count} file of the app could not be read|{count} files of the app could not be read', { count: said.length })}
        actions={<Button onClick={() => ask({ type: 'files-seen' })}>{say('OK')}</Button>}
      >
        {said.map(({ name, title, doing, youCan, aside }) => (
          <span key={name} className="unread">
            {said.length > 1 && <b>{title}. </b>}
            {doing} {youCan} {aside && say("Files that could not be read are not deleted. They are kept in the data folder of the app with the name '{name}'.", { name: aside })}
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
      <h1>{say('The app is getting ready')}</h1>
      {platform() === 'mac' && (
        <p className="sui-muted">
          {say('If the Mac asks for a password, enter the login password of the Mac and press Allow. This is needed only once, to take over the Instagram login of the earlier version.')}
        </p>
      )}
    </main>
  );
}
