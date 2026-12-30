// Every screen and its views in one table. The menu, the path at the top, the search and the
// title of the window are made of it, so that a new screen is known everywhere at once.
import { inEachLanguage, type IconName } from 'muselens-ui';
import { address } from '../base/place';
import { say } from '../words/say';

/** `home`: only where the photos and the settings may be opened. `words`: what one may look for. */
export type View = { label: string; icon?: IconName; home?: true; words?: string };
type Screen = { path: string; label: string; icon: IconName; group?: string; home?: true; words?: string; views?: Readonly<Record<string, View>> };

export const SCREENS = inEachLanguage(() => {
  const photos = say('Photos');
  const collecting = say('Collecting photos');
  const system = say('System');
  return {
    progress: { path: '/app/progress', label: say('Overview'), icon: 'activity', words: say('today, running, waiting, problems') },
    gallery: { path: '/app/gallery', label: say('Gallery'), icon: 'images', group: photos, home: true, words: say('photos, captions') },
    cleanup: {
      path: '/app/cleanup',
      label: say('Clean up'),
      icon: 'copy-check',
      group: photos,
      home: true,
      views: {
        same: { label: say('Identical photos'), words: say('duplicates') },
        similar: { label: say('Similar photos') },
        trash: { label: say('Trash'), words: say('delete, put back') },
        nas: { label: say('NAS check'), words: say('missing, damaged, schedule') },
      },
    },
    profiles: { path: '/app/profiles', label: say('Profiles'), icon: 'users', group: collecting, words: say('accounts, folders, priority') },
    collections: {
      path: '/app/collections',
      label: say('Collections'),
      icon: 'list-checks',
      group: collecting,
      home: true,
      views: { now: { label: say('Now') }, history: { label: say('History'), words: say('done, failed, cancelled') } },
    },
    computers: { path: '/app/computers', label: say('Computers'), icon: 'monitor', group: collecting, home: true, words: say('connect, install the app') },
    server: {
      path: '/app/server',
      label: say('Server'),
      icon: 'server',
      group: system,
      views: {
        health: { label: say('Health and version'), words: say('update, maintenance, backup') },
        storage: { label: say('Storage'), home: true, words: say('NAS, database') },
        changes: { label: say('Changes'), home: true, words: say('who changed what, record') },
      },
    },
    settings: {
      path: '/app/settings',
      label: say('Settings'),
      icon: 'settings-2',
      group: system,
      views: {
        collecting: { label: say('Collecting photos'), icon: 'activity', home: true, words: say('speed, limit, hours, photos to keep') },
        range: { label: say('Dates and posts'), icon: 'calendar-clock', home: true, words: say('first day, last day, number of posts, retry, time zone') },
        captions: { label: say('Captions'), icon: 'sparkles', home: true, words: say('model, Ollama') },
        apps: { label: say('Apps'), icon: 'laptop', home: true, words: say('theme, window, start') },
        nas: { label: say('NAS check'), icon: 'hard-drive', home: true, words: say('schedule') },
        notifications: { label: say('Notifications'), icon: 'bell', words: say('phone') },
        logs: { label: say('Logs'), icon: 'scroll-text', home: true, words: say('detail, trouble') },
        security: { label: say('Password'), icon: 'lock', home: true, words: say('security, sign in') },
      },
    },
  } as const satisfies Record<string, Screen>;
});
export type ScreenName = keyof typeof SCREENS;
export type ViewName<S extends ScreenName> = (typeof SCREENS)[S] extends { views: infer V } ? keyof V & string : never;
export const NAMES = Object.keys(SCREENS) as ScreenName[];

const screen = (name: ScreenName): Screen => SCREENS[name];
export const viewsOf = (name: ScreenName, atHome: boolean) =>
  Object.entries(screen(name).views ?? {}).filter(([, view]) => atHome || !view.home);
/** At another address the screens with photos and settings are not there. */
export const isOpen = (name: ScreenName, atHome: boolean) => atHome || !screen(name).home;

export const screenOf = (path: string): ScreenName => NAMES.find((name) => SCREENS[name].path === path) ?? 'progress';
export const leadsTo = <S extends ScreenName>(name: S, view?: ViewName<S>) => address(SCREENS[name].path, { view });

/** The view that the address names, or the first one that is open here. */
export function viewOf<S extends ScreenName>(name: S, query: URLSearchParams, atHome = true): ViewName<S> {
  const open = viewsOf(name, atHome).map(([view]) => view);
  const asked = query.get('view') ?? '';
  return (open.includes(asked) ? asked : open[0]) as ViewName<S>;
}
