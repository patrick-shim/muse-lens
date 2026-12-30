import { useState } from 'react';
import {
  Button,
  Dialog,
  IconButton,
  ManageProfiles,
  Notice,
  Segmented,
  Tag,
  count,
  profileLabel,
  requestProblem,
} from '../../../../../ui/src';
import { changing, holding } from '../../shared/presentation';
import { MOST_CHOSEN, type AppView, type Choice } from '../../shared/view';
import { EVERY, holders, placeElsewhere, shares } from '../../shared/schedule-words';
import { ask, here, requests } from '../parts/bridge';
import { useChosen, useDirectory } from '../parts/hooks';
import { Schedule } from './Schedule';
import { say } from '../../shared/words/say';

/** The same screen as on the server, reached with the key of this computer. */
export function Profiles({ view, adding, onSettings, onCollect }: { view: AppView; /** With the form for a new one open. */ adding: boolean; onSettings: () => void; onCollect: () => void }) {
  const [asked, setAsked] = useState<{ title: string; go: () => void }>();
  const several = useChosen();
  const { schedule } = view;
  const all = shares(view, here());
  const held = holders(all);
  const { profiles, now, search, setSearch, filter, setFilter } = useDirectory(view);
  const { read, problem } = profiles;
  const words = problem && requestProblem(problem.code);
  const take = ({ name }: Choice) => {
    ask({ type: 'switch-profile', name });
    onCollect();
  };
  /** The owner is asked first where the present work would have to stop. */
  const orAsk = (title: string, held: boolean, go: () => void) => (held ? setAsked({ title, go }) : go());
  const takeAll = (names: readonly string[]) => {
    ask({ type: 'collect-chosen', names: [...names], switch: true });
    several.end();
    onCollect();
  };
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
                  {say('Open Settings')}
                </Button>
              ) : (
                <Button icon="refresh-cw" onClick={() => read(true)}>
                  {say('Read again')}
                </Button>
              )
            }
          >
            {problem.code === 'network'
              ? say('Check that you are connected to the network at home or to the VPN. Once connected, it reads again by itself.')
              : problem.code === 'server_too_old'
                ? `${words.doing} ${words.youCan}`
                : words.youCan}
          </Notice>
        </div>
      )}
      {schedule && !several.now && (
        <Schedule schedule={schedule} all={all} view={view} onChange={({ set, every, profiles, of }) => several.begin(profiles.map(({ username }) => username), { number: set, every, ...(of ? { of } : {}) })} onComing={(left) => several.begin(left, undefined, left)} />
      )}
      <ManageProfiles
        {...profiles}
        requests={requests}
        adding={adding}
        {...(view.faces ? { pictures: view.faces } : {})}
        extra={({ username }) => {
          const choice = view.engine.choices.find(({ name }) => name === username);
          const place = schedule && !choice?.stopped ? placeElsewhere(schedule, username) : undefined;
          return choice && <Take view={view} choice={choice} place={place} onTake={(held) => orAsk(say('Collect {name} now?', { name: choice.folder ?? choice.name }), held, () => take(choice))} />;
        }}
        held={({ username }) => {
          const by = held.get(username) ?? [];
          return (
            <>
              {by.length > 1 && <Tag tone="warn">{say('Chosen on {count} computers', { count: by.length })}</Tag>}
              {by.map(({ computer, name, here, note }) => (
                <Tag key={computer} tone={here ? 'select' : 'other'}>
                  {name}, {note}
                </Tag>
              ))}
            </>
          );
        }}
        choosing={
          several.now && {
            names: several.now.names,
            full: several.full,
            onToggle: (name) => several.toggle(name),
            ...(schedule ? { elsewhere: (name: string) => placeElsewhere(schedule, name, several.now?.set, view.engine.chosen?.left) } : {}),
            ...(several.now.set ? { onMove: (name: string) => several.toggle(name, true) } : {}),
          }
        }
        tools={
          filter !== 'archived' && (
            <Several
              view={view}
              several={several}
              onTake={(names) => orAsk(say('Collect the {profiles} chosen profiles now?', { profiles: count(names.length) }), holding(view.run), () => takeAll(names))}
            />
          )
        }
        now={now}
        search={search}
        onSearch={setSearch}
        filter={filter}
        onFilter={setFilter}
      />
      <Dialog open={asked !== undefined} title={asked?.title ?? ''} onClose={() => setAsked(undefined)}>
        {asked && (
          <>
            <p className="sui-muted">{changing(view.run)}</p>
            <Button tone="primary" icon="play" onClick={asked.go}>
              {say('Change')}
            </Button>
          </>
        )}
      </Dialog>
    </>
  );
}

/** Chooses several profiles, to collect from only these now, or for a set that comes again and again. */
function Several({ view: { engine, run, schedule }, several, onTake }: { view: AppView; several: ReturnType<typeof useChosen>; onTake: (names: readonly string[]) => void }) {
  const { now, full, begin, end, rhythm, sooner, toggle } = several;
  if (!now)
    return (
      <div className="manage-tools">
        <Button icon="check" onClick={() => begin()}>
          {say('Choose several to collect')}
        </Button>
      </div>
    );
  const { names, moved, set, was } = now;
  const off = !names.length || engine.connection !== 'connected';
  const many = names.length ? say('{chosen}/{most} chosen. {note}', { chosen: count(names.length), most: MOST_CHOSEN, note: full ? say('That is the most') : say('They are collected in the order you chose') }) : say('Choose the profiles to collect, up to {most}', { most: MOST_CHOSEN });
  const place = set ? `${set.of ? say('Set {number} of {computer}', { computer: set.of.name, number: set.number }) : say('Set {number}', { number: set.number })}: ` : was ? `${say('Collect now')}: ` : '';
  const label = (name: string) => profileLabel(name, engine.choices.find((choice) => choice.name === name)?.folder);
  return (
    <div className="manage-tools" role="group" aria-label={say('Choose profiles to collect')}>
      <b role="status">
        {place}
        {many}
      </b>
      {set && <Segmented label={say('Interval')} value={set.every} onChange={rhythm} options={EVERY} />}
      <Button onClick={end}>{say('Cancel')}</Button>
      {set ? (
        <Button
          tone="primary"
          icon="check"
          disabled={off || schedule?.busy !== false}
          onClick={() => {
            ask({ type: 'schedule', names: [...names], every: set.every, set: set.number, ...(moved.length ? { take: [...moved] } : {}), ...(set.of ? { computer: set.of.computer } : {}), ...(was ? { was: { names: [...was.names], every: was.every } } : {}) });
            end();
          }}
        >
          {say('Save the set')}
        </Button>
      ) : was ? (
        <Button
          tone="primary"
          icon="check"
          disabled={off}
          onClick={() => {
            ask({ type: 'change-chosen', names: [...names], was: [...was.names] });
            end();
          }}
        >
          {say('Collect these')}
        </Button>
      ) : (
        <Button tone="primary" icon="play" disabled={off || engine.switching || run.step === 'stop'} onClick={() => onTake(names)}>
          {say('Collect only the chosen profiles')}
        </Button>
      )}
      {names.length > 0 && (
        <ol className="share-order" aria-label={say('Order')}>
          {names.map((name, at) => (
            <li key={name}>
              {at > 0 && <IconButton icon="chevron-left" label={say('Move {name} forward', { name: label(name) })} onClick={() => sooner(name)} />}
              {at + 1}. {label(name)}
              <IconButton icon="x" label={say('Take out {name}', { name: label(name) })} onClick={() => toggle(name)} />
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}

/** Collects from this profile now. */
function Take({ view: { run, engine }, choice, place, onTake }: { view: AppView; choice: Choice; /** Another computer has it there. */ place: string | undefined; onTake: (held: boolean) => void }) {
  const held = holding(run);
  if (held && run.profile === choice.name) return <Tag tone="select">{run.state === 'waiting' ? say('Resting') : say('Collecting now')}</Tag>;
  const words = choice.stopped ? say('Continue collecting') : say('Collect now');
  return (
    <Button tone="quiet" icon="play" aria-label={`${profileLabel(choice.name, choice.folder)} ${words}`} {...(place ? { title: say('{place}, so it cannot be collected here now', { place }) } : {})} disabled={place !== undefined || engine.connection !== 'connected' || engine.switching || run.step === 'stop'} onClick={() => onTake(held)}>
      {words}
    </Button>
  );
}
