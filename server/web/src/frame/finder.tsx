// One field that leads to every page, every group of settings and every profile.
import { useState, type KeyboardEvent } from 'react';
import { Icon, TextField, profileLabel, type IconName } from 'muselens-ui';
import { Link } from '../base/link';
import { address, go } from '../base/place';
import { say } from '../words/say';
import { useFoundProfiles } from './hooks';
import { isOpen, leadsTo, NAMES, SCREENS, viewsOf, type ScreenName } from './screens';

type Place = { href: string; label: string; under?: string; icon: IconName; words?: string | undefined };

function places(atHome: boolean): Place[] {
  return NAMES.filter((name) => isOpen(name, atHome)).flatMap((name: ScreenName) => {
    const screen = SCREENS[name];
    const { label, icon } = screen;
    return [
      { href: leadsTo(name), label, icon, words: 'words' in screen ? screen.words : undefined },
      ...viewsOf(name, atHome).map(([view, one]) => ({
        href: address(screen.path, { view }),
        label: one.label,
        under: label,
        icon: one.icon ?? icon,
        words: one.words,
      })),
    ];
  });
}
const plain = (text: string) => text.normalize('NFC').toLowerCase();

export function Finder({ atHome, onDone }: { atHome: boolean; onDone: () => void }) {
  const [text, setText] = useState('');
  const [at, setAt] = useState(0);
  const wanted = plain(text.trim().replace(/^@/, ''));
  const profiles = useFoundProfiles(wanted);
  const shown: Place[] = [
    // Without a word it is the menu: the screens alone.
    ...places(atHome).filter(({ label, under, words }) => (wanted ? plain([label, under, words].join(' ')).includes(wanted) : !under)),
    ...(wanted ? profiles : []).map((one) => ({ href: address(SCREENS.profiles.path, { profile: one.username }), label: profileLabel(one.username, one.folder), under: SCREENS.profiles.label, icon: 'user-round' as const })),
  ];
  const chosen = Math.min(at, shown.length - 1);
  const keys = (event: KeyboardEvent) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step && shown.length) setAt((chosen + step + shown.length) % shown.length);
    else if (event.key === 'Enter' && shown[chosen]) {
      go(shown[chosen].href);
      onDone();
    } else return;
    event.preventDefault();
  };
  return (
    <div className="frame-finder">
      <TextField
        label={say('Go to')}
        hideLabel
        autoFocus
        icon="search"
        placeholder={say('Name of a page, a setting or a profile')}
        autoCapitalize="none"
        autoCorrect="off"
        spellCheck={false}
        value={text}
        onChange={(event) => {
          setText(event.target.value);
          setAt(0);
        }}
        onKeyDown={keys}
      />
      <ul aria-label={say('Places')}>
        {shown.map(({ href, label, under, icon }, index) => (
          <li key={href}>
            <Link href={href} data-chosen={index === chosen ? '' : undefined} onClick={onDone}>
              <Icon name={icon} />
              <b>{label}</b>
              {under && <span>{under}</span>}
            </Link>
          </li>
        ))}
      </ul>
      {shown.length === 0 && <p className="sui-muted">{say('Nothing has this name.')}</p>}
    </div>
  );
}
