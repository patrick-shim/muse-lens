import { Button, Facts, Icon, PRODUCT_NAME, type IconName } from '../../../../../ui/src';
import type { AppView, UpdateView } from '../../shared/view';
import { ask } from './bridge';
import { logo } from './logo';
import { inEachLanguage, locale } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

const LOOKS: Record<UpdateView['state'], IconName> = {
  unknown: 'clock',
  latest: 'check',
  fetching: 'refresh-cw',
  ready: 'sparkles',
  installing: 'refresh-cw',
  failed: 'triangle-alert',
};
/** Before this computer is connected, nobody can tell. */
const NOBODY = inEachLanguage((): UpdateView => ({ state: 'unknown', title: say('New versions do not come yet'), text: say('Once the server is connected, the app changes to the newest version by itself.'), now: false, look: false }));

/** While its version is not known. */
const SERVER = inEachLanguage(() => ({ connected: say('Version not known'), checking: say('Checking'), problem: say('Not reached now'), unread: say('The answer could not be read'), needs_code: say('Shown once connected') }));

/** The command line shows all that are kept. */
const SHOWN = 3;
const day = inEachLanguage(() => new Intl.DateTimeFormat(locale(), { month: 'long', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }));

/** A number and, small beside it, its build: one version is built many times. */
function Made({ version, build, at }: { version: string; build: number | undefined; at: number | undefined }) {
  return (
    <>
      {version}
      {build !== undefined && <span className="made" title={at === undefined ? undefined : say('made on {day}', { day: day.format(at) })}> {say('build {build}', { build })}</span>}
    </>
  );
}

/** Always in the bar: the version, which opens a card about it. */
export function Version({ view }: { view: AppView }) {
  const { state } = view.update ?? NOBODY;
  const fresh = state === 'ready' || state === 'fetching' || state === 'installing';
  return (
    <>
      <button className="version" popoverTarget="version-card" data-state={state} aria-label={say('Version {version}{more}', { version: view.version, more: fresh || state === 'failed' ? `, ${view.update!.title}` : '' })} title={say('About this version')}>
        {view.version}
        {fresh && <i />}
      </button>
      <section id="version-card" className="version-card" popover="auto" aria-label={say('About this version')}>
        <VersionFacts view={view} />
      </section>
    </>
  );
}

/** The card itself, also in the settings: whether it is the newest, what is new in it, and the server beside it. */
export function VersionFacts({ view }: { view: AppView }) {
  const update = view.update ?? NOBODY;
  const { connection } = view.engine;
  return (
    <div className="version-facts">
      <header>
        <img src={logo} alt="" />
        <div>
          <b>{view.version}</b>
          <span>
            {say('{product}, build {build}', { product: PRODUCT_NAME, build: view.build })}
          </span>
        </div>
      </header>
      <div className="version-state" data-state={update.state}>
        <span>
          <Icon name={LOOKS[update.state]} />
        </span>
        <div>
          <b>{update.title}</b>
          <p>{update.text}</p>
          {update.now && (
            <Button tone="primary" onClick={() => ask({ type: 'update-now' })}>
              {say('Change now')}
            </Button>
          )}
          {update.look && <Button onClick={() => ask({ type: 'update-look' })}>{say('Check now')}</Button>}
        </div>
      </div>
      {!!view.updates?.length && (
        <div className="version-notes">
          <h3>{say('Earlier updates')}</h3>
          <ul>
            {view.updates.slice(0, SHOWN).map(({ at, title, text, worked }) => (
              <li key={at}>
                {title} <small>{day.format(at)}{!worked && `, ${text}`}</small>
              </li>
            ))}
          </ul>
        </div>
      )}
      {view.notes.length > 0 && (
        <div className="version-notes">
          <h3>{say('New in this version')}</h3>
          <ul>
            {view.notes.map((note) => (
              <li key={note}>{note}</li>
            ))}
          </ul>
        </div>
      )}
      <Facts
        way="ends"
        className="version-parts"
        facts={[
          { label: say('Client'), value: <Made version={view.version} build={view.build} at={view.made} /> },
          { label: say('Server'), value: view.serverVersion ? <Made version={view.serverVersion} build={view.serverBuild} at={view.serverMade} /> : <span>{SERVER[connection]}</span> },
          { label: 'DB', value: view.databaseVersion ?? <span>{SERVER[connection]}</span> },
        ]}
      />
    </div>
  );
}

/** Small, under the state of the connection: each of the three is raised alone, so they may differ. */
export function VersionLine({ view }: { view: AppView }) {
  return (
    <span className="version-line">
      <span className="own">{say('Client')} <Made version={view.version} build={view.build} at={view.made} /> · </span>
      {say('Server')} <Made version={view.serverVersion ?? say('unknown')} build={view.serverBuild} at={view.serverMade} />
      <span className="database"> · DB {view.databaseVersion ?? say('unknown')}</span>
    </span>
  );
}
