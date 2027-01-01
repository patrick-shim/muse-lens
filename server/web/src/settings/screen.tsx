// Everything that can be set, in groups. The list says in a few words how each is set now, so
// that one sees it without opening it. Within a group the usual choices come first.
import type { ReactNode } from 'react';
import { Icon, PHOTO_CHOICES, Page, DeveloperMode, PageHead, PaceSettings, Panel, Segmented, SettingRow, Skeleton, count } from 'muselens-ui';
import type { PhotoChoice } from '../../../generated/web-v1';
import { useArchiveCheck } from '../cleanup/check';
import { Schedule } from '../cleanup/nas';
import { GoButton, Link } from '../base/link';
import { address, type Place } from '../base/place';
import { NotRead, Refused } from '../base/reading';
import { leadsTo, SCREENS, viewOf, viewsOf, type ViewName } from '../frame/screens';
import { PhonesPanel } from '../phone/panel';
import { say } from '../words/say';
import { AppRows, AppsPanel, useWhose } from './apps';
import { useSettings } from './data';
import { Finer } from './parts';
import { PasswordPanel } from './password';
import { RangeView, rangeWords } from './range';
import { rulesOf, useRules } from './rules';

type Group = ViewName<'settings'>;
const PATH = SCREENS.settings.path;

function Groups({ current, atHome, said }: { current: Group; atHome: boolean; said: Partial<Record<Group, string | undefined>> }) {
  return (
    <nav className="set-list" aria-label={say('Groups of settings')}>
      {viewsOf('settings', atHome).map(([name, { label, icon }]) => (
        <Link key={name} href={address(PATH, { view: name })} aria-current={name === current ? 'page' : undefined}>
          <Icon name={icon ?? 'settings-2'} />
          <span>
            <b>{label}</b>
            {said[name as Group] && <small>{said[name as Group]}</small>}
          </span>
          <Icon name="chevron-right" />
        </Link>
      ))}
    </nav>
  );
}

/** What these computers may be asked. At another address nothing of it is read. */
function useAll() {
  const settings = useSettings();
  const rules = useRules();
  const nas = useArchiveCheck();
  // A version holds the rules and the photos to save, so a new one of either shows in both.
  const { photos } = settings;
  const both = <Asked extends unknown[]>(asks: (...asked: Asked) => Promise<boolean>, other: () => void) => async (...asked: Asked) => {
    const done = await asks(...asked);
    if (done) other();
    return done;
  };
  return {
    ...settings,
    photos: { ...photos, change: both(photos.change, rules.read) },
    rules: { ...rules, save: both(rules.save, photos.read), use: both(rules.use, photos.read) },
    nas,
  };
}
type All = ReturnType<typeof useAll>;

function Collecting({ speed, photos, apps }: All) {
  const whose = useWhose(apps);
  return (
    <>
      {!speed.facts && !speed.problem && <Skeleton height={320} />}
      {speed.facts && (
        <Panel title={say('How much and when')}>
          <p className="sui-muted">{say('Counts for all computers together, to protect your account.')}</p>
          <PaceSettings all pace={speed.facts} busy={speed.busy} onChange={speed.change} />
          <DeveloperMode pace={speed.facts} busy={speed.busy} onChange={speed.change} />
        </Panel>
      )}
      {photos.facts && (
        <Panel title={say('Which photos')}>
          <SettingRow title={say('Photos to save')} note={say('A collection that runs keeps the choice it began with. The line for photos in doubt is drawn in the app, where the photos are seen.')}>
            <Segmented<PhotoChoice> label={say('Photos to save')} value={photos.facts.choice} onChange={(choice) => photos.change({ choice })} options={PHOTO_CHOICES} />
          </SettingRow>
          <SettingRow title={say('Dates and number of posts')} note={say('Only a part of a profile, such as this year.')}>
            <GoButton href={leadsTo('settings', 'range')}>{say('Open')}</GoButton>
          </SettingRow>
        </Panel>
      )}
      <AppsPanel title={say('On the computers')} names={['auto_resume', 'notify']} apps={apps} whose={whose} />
    </>
  );
}

function Captions({ apps }: All) {
  const whose = useWhose(apps);
  return (
    <AppsPanel title={say('Captions')} lead={say('Captions are turned on in the app of the computer that writes them.')} names={['caption_model']} apps={apps} whose={whose}>
      <SettingRow title={say('Photos without a caption')} note={say('Look at them and have captions written.')}>
        <GoButton href={address(SCREENS.gallery.path, { view: 'without_caption' })}>{say('Show')}</GoButton>
      </SettingRow>
      <Finer>
        <AppRows names={['ollama_address']} apps={apps} whose={whose} />
      </Finer>
    </AppsPanel>
  );
}

function Apps({ apps }: All) {
  return <AppsPanel title={say('Look and window')} names={['language', 'theme', 'start_minimized', 'auto_minimize', 'ticker']} apps={apps} whose={useWhose(apps)} />;
}

function Logs({ apps }: All) {
  const whose = useWhose(apps);
  return (
    <AppsPanel title={say('Logs')} lead={say('They tell what the apps did. They never hold a password or a photo.')} names={['send_logs', 'detailed_tracing']} apps={apps} whose={whose}>
      <Finer>
        <AppRows names={['log_level', 'log_keep_mb']} apps={apps} whose={whose} />
      </Finer>
    </AppsPanel>
  );
}

function Nas({ nas: { check, problem, refused, read, plan } }: All) {
  if (!check) return problem ? <NotRead problem={problem} again={read} /> : <Skeleton height={240} />;
  return (
    <>
      <Refused problem={refused} />
      <Schedule check={check} plan={plan} />
      <Panel title={say('By hand')}>
        <SettingRow title={say('Check now, and see the last result')}>
          <GoButton href={leadsTo('cleanup', 'nas')}>{say('Open')}</GoButton>
        </SettingRow>
      </Panel>
    </>
  );
}

const GROUPS: Readonly<Record<Exclude<Group, 'notifications'>, (all: All) => ReactNode>> = {
  collecting: Collecting,
  range: ({ rules }) => <RangeView now={rules} />,
  captions: Captions,
  apps: Apps,
  nas: Nas,
  logs: Logs,
  security: () => <PasswordPanel />,
};

/** How each group is set, in a few words. */
function told({ speed, photos, apps, rules, nas }: All): Partial<Record<Group, string | undefined>> {
  const all = apps.facts?.all;
  const offer = speed.facts?.offers.find((one) => one.speed === speed.facts?.speed);
  const choice = PHOTO_CHOICES.find((one) => one.value === photos.facts?.choice)?.label;
  const theme = all?.['theme']?.value;
  return {
    collecting: [offer && say('{posts} posts a day', { posts: count(offer.posts_a_day) }), choice].filter(Boolean).join(', '),
    range: rules.facts && rangeWords(rulesOf(rules.facts)),
    captions: all?.['caption_model'] && String(all['caption_model'].value),
    apps: theme === undefined ? undefined : theme === 'light' ? say('Light') : theme === 'dark' ? say('Dark') : say('As the computer'),
    nas: nas.check && (nas.check.schedule.on ? say('Every {hours} hr', { hours: nas.check.schedule.every_hours }) : say('By hand only')),
    logs: all?.['send_logs'] && (all['send_logs'].value ? say('Kept on the server') : say('Kept on each computer')),
  };
}

function AtHome({ place, now }: { place: Place; now: Date }) {
  const all = useAll();
  const group = viewOf('settings', place.query);
  const { speed, photos, apps } = all;
  const three = [speed, photos, apps];
  // The same trouble has one notice, whichever of them met it first.
  const problem = three.find((one) => one.problem)?.problem;
  const refused = three.find((one) => one.refused)?.refused;
  const Shown = group === 'notifications' ? undefined : GROUPS[group];
  return (
    <Layout place={place} group={group} atHome said={told(all)}>
      <NotRead problem={problem} again={() => three.forEach((one) => one.problem && one.read())} />
      <Refused problem={refused} />
      {Shown ? <Shown key={group} {...all} /> : <PhonesPanel now={now} />}
    </Layout>
  );
}

function Layout({ place, group, atHome, said, children }: { place: Place; group: Group; atHome: boolean; said: Partial<Record<Group, string | undefined>>; children: ReactNode }) {
  return (
    <Page>
      <PageHead title={SCREENS.settings.label} lead={say('What you change here reaches the apps by itself, and what is changed there shows here.')} />
      {/* On a phone the list and a group are a step apart. */}
      <div className="set-columns" data-opened={place.query.has('view') ? '' : undefined}>
        <Groups current={group} atHome={atHome} said={said} />
        <div className="set-group">
          <h2 className="set-title">{viewsOf('settings', atHome).find(([name]) => name === group)?.[1].label}</h2>
          {children}
        </div>
      </div>
    </Page>
  );
}

export function SettingsScreen({ place, atHome, now }: { place: Place; atHome: boolean; now: Date }) {
  if (atHome) return <AtHome place={place} now={now} />;
  return (
    <Layout place={place} group="notifications" atHome={false} said={{}}>
      <PhonesPanel now={now} />
    </Layout>
  );
}
