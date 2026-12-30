// The views of one screen, side by side under its title. Each has an address of its own.
import { Link } from '../base/link';
import { address } from '../base/place';
import { say } from '../words/say';
import { SCREENS, viewsOf, type ScreenName, type ViewName } from './screens';

export function Views<S extends ScreenName>({ of, current, atHome = true }: { of: S; current: ViewName<S>; atHome?: boolean }) {
  const views = viewsOf(of, atHome);
  if (views.length < 2) return null;
  return (
    <nav className="frame-views" aria-label={say('Views of {screen}', { screen: SCREENS[of].label })}>
      {views.map(([name, { label }]) => (
        <Link key={name} href={address(SCREENS[of].path, { view: name })} aria-current={name === current ? 'page' : undefined}>
          {label}
        </Link>
      ))}
    </nav>
  );
}
