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
          return choice && <Take view={view} choice={choice} place={place} onTake={(held) => orAsk(`이제 ${choice.folder ?? choice.name} 프로필을 받을까요?`, held, () => take(choice))} />;
        }}
        held={({ username }) => {
          const by = held.get(username) ?? [];
          return (
            <>
              {by.length > 1 && <Tag tone="warn">{by.length}대가 겹쳐 고름</Tag>}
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
              onTake={(names) => orAsk(`이제 고른 프로필 ${count(names.length)}개를 받을까요?`, holding(view.run), () => takeAll(names))}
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
              바꾸기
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
          여러 개 골라 받기
        </Button>
      </div>
    );
  const { names, moved, set, was } = now;
  const off = !names.length || engine.connection !== 'connected';
  const many = names.length ? `${count(names.length)}/${MOST_CHOSEN}개를 골랐습니다. ${full ? '여기까지 고를 수 있습니다' : '고른 순서대로 받습니다'}` : `받을 프로필을 고르세요. ${MOST_CHOSEN}개까지 됩니다`;
  const place = set ? `${set.of ? `${set.of.name}의 ` : ''}묶음 ${set.number}: ` : was ? '지금 받기: ' : '';
  const label = (name: string) => profileLabel(name, engine.choices.find((choice) => choice.name === name)?.folder);
  return (
    <div className="manage-tools" role="group" aria-label="받을 프로필 고르기">
      <b role="status">
        {place}
        {many}
      </b>
      {set && <Segmented label="받는 주기" value={set.every} onChange={rhythm} options={EVERY} />}
      <Button onClick={end}>그만두기</Button>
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
          묶음 저장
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
          이대로 받기
        </Button>
      ) : (
        <Button tone="primary" icon="play" disabled={off || engine.switching || run.step === 'stop'} onClick={() => onTake(names)}>
          고른 프로필만 받기
        </Button>
      )}
      {names.length > 0 && (
        <ol className="share-order" aria-label="받는 순서">
          {names.map((name, at) => (
            <li key={name}>
              {at > 0 && <IconButton icon="chevron-left" label={`${label(name)} 앞으로`} onClick={() => sooner(name)} />}
              {at + 1}. {label(name)}
              <IconButton icon="x" label={`${label(name)} 빼기`} onClick={() => toggle(name)} />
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
  if (held && run.profile === choice.name) return <Tag tone="select">{run.state === 'waiting' ? '쉬는 중' : '받는 중'}</Tag>;
  const words = choice.stopped ? '이어서 받기' : '지금 받기';
  return (
    <Button tone="quiet" icon="play" aria-label={`${profileLabel(choice.name, choice.folder)} ${words}`} {...(place ? { title: `${place}에 있어 여기서 지금 받을 수 없습니다` } : {})} disabled={place !== undefined || engine.connection !== 'connected' || engine.switching || run.step === 'stop'} onClick={() => onTake(held)}>
      {words}
    </Button>
  );
}
