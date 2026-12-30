// The profiles that a computer collects from by itself, again and again. What the card shows is
// changed right there.
import { useState } from 'react';
import type { ChosenOfComputer } from '../../../../../server/generated/web-v1';
import { Button, Dialog, IconButton, Panel, Tag, profileLabel } from '../../../../../ui/src';
import { freeSet, placesOf, setOf, without, type Part, type Share } from '../../shared/schedule-words';
import type { AppView, ScheduleView } from '../../shared/view';
import { ask, here as called } from '../parts/bridge';

export type Changed = Pick<ChosenOfComputer, 'set' | 'every' | 'profiles'> & { /** One of another computer. */ of?: { computer: string; name: string } };
/** `from`: it is of another computer. */
type Ending = ChosenOfComputer & { from?: string };

/** Which computer has which profiles: with a rhythm, and picked to be received now. */
export function Schedule({ schedule, all, view, onChange, onComing }: { schedule: ScheduleView; all: readonly Share[]; view: AppView; onChange: (set: Changed) => void; /** Changes those that are to be received now. */ onComing: (left: readonly string[]) => void }) {
  const [ending, setEnding] = useState<Ending>();
  const [twice, setTwice] = useState<string>();
  const { mine, sets, busy } = schedule;
  const free = freeSet(schedule);
  const label = (name: string) => profileLabel(name, view.engine.choices.find((choice) => choice.name === name)?.folder);
  const takeOut = (share: Share, part: Part, name: string) => {
    const command = without(view, share, part, name);
    const plan = part.set && setOf(schedule, share.computer, share.here, part.set.number);
    // Without its last one the set is gone, so the owner is asked first.
    if (plan && command && !command.names.length) setEnding({ ...plan, ...(share.here ? {} : { from: share.name }) });
    else if (command) ask(command);
  };
  return (
    <div className="said">
      <Panel title="컴퓨터마다 고른 프로필">
        <div className="shares">
          {all.map((share) => (
            <section key={share.computer} aria-label={share.name}>
              <h3>
                <Tag tone={share.here ? 'select' : 'other'}>{share.name}</Tag>
                {(share.gone || share.quiet) && <Tag tone="warn">{share.gone ? '연결을 끊은 컴퓨터' : share.quiet}</Tag>}
              </h3>
              {share.parts.map((part) => (
                <div key={part.note} className="share">
                  <div className="share-head">
                    <b>{part.note}</b>
                    <span>
                      {part.profiles.length}/{schedule.most}개
                    </span>
                    {part.set && (
                      <span className="sui-muted">
                        {part.set.every}, {part.set.turn}
                      </span>
                    )}
                    <PartDo {...{ schedule, view, share, part, onChange, onComing }} onEnd={setEnding} />
                  </div>
                  <ul aria-label={`${share.name}, ${part.note}`}>
                    {part.profiles.map((one) => (
                      <li key={one.name} data-state={one.state === '받는 중' ? 'now' : one.state === '끝남' ? 'done' : undefined}>
                        {label(one.name)}
                        {one.state && <small>{one.state}</small>}
                        {one.also.length > 0 && (
                          <Button className="share-twice" title="어디에서 뺄지 고르기" onClick={() => setTwice(one.name)}>
                            {one.also.join(', ')}도 고름
                          </Button>
                        )}
                        {without(view, share, part, one.name) && <IconButton icon="x" label={`${label(one.name)} ${part.note}에서 빼기`} disabled={busy} onClick={() => takeOut(share, part, one.name)} />}
                      </li>
                    ))}
                  </ul>
                </div>
              ))}
              {share.here && !mine.length && <p className="sui-muted">프로필을 묶음에 넣어 두면 정한 주기마다 저절로 받습니다. 앱이 켜져 있어야 합니다.</p>}
              {share.here && schedule.paused && mine.length > 0 && <p className="sui-muted">일시정지했습니다. 다시 시작할 때까지 차례가 와도 받지 않습니다.</p>}
              {share.here && (
                <div className="share-do">
                  {mine.length > 0 && (schedule.paused || !['working', 'waiting'].includes(view.run.state)) && (
                    <Button onClick={() => ask({ type: schedule.paused ? 'resume' : 'pause' })}>{schedule.paused ? '다시 시작' : '차례가 와도 받지 않기'}</Button>
                  )}
                  {free === undefined ? (
                    <small className="sui-muted">한 컴퓨터에 묶음은 {sets}개까지입니다</small>
                  ) : (
                    <Button icon="calendar-clock" disabled={busy} onClick={() => onChange({ set: free, every: 'two_weeks', profiles: [] })}>
                      {mine.length ? '묶음 하나 더 만들기' : '묶음 만들기'}
                    </Button>
                  )}
                </div>
              )}
            </section>
          ))}
        </div>
      </Panel>
      <Dialog open={ending !== undefined} title={ending?.from ? `${ending.from}의 묶음 ${ending.set}, 지울까요?` : `묶음 ${ending?.set ?? ''}, 그만 받을까요?`} onClose={() => setEnding(undefined)}>
        <p className="sui-muted">이 묶음만 없어집니다. 받은 사진은 그대로 있고, 이 프로필들은 다시 전체 수집에서 받습니다.</p>
        <Button
          tone="primary"
          disabled={busy}
          onClick={() => {
            if (ending) ask(ends(ending));
            setEnding(undefined);
          }}
        >
          {ending?.from ? '지우기' : '그만 받기'}
        </Button>
      </Dialog>
      <Dialog open={twice !== undefined} title={`${twice ? label(twice) : ''}, 어디에서 뺄까요?`} onClose={() => setTwice(undefined)}>
        <p className="sui-muted">뺀 곳에서만 받지 않습니다. 받은 사진은 그대로 있습니다.</p>
        {twice &&
          placesOf(all, twice).map(({ share, part }) =>
            without(view, share, part, twice) ? (
              <Button
                key={share.computer + part.note}
                disabled={busy}
                onClick={() => {
                  setTwice(undefined);
                  takeOut(share, part, twice);
                }}
              >
                {share.name}, {part.note}에서 빼기
              </Button>
            ) : (
              <p key={share.computer + part.note} className="sui-muted">
                {share.name}, {part.note}: 그 컴퓨터의 앱에서 뺄 수 있습니다.
              </p>
            ),
          )}
      </Dialog>
    </div>
  );
}

/** One that is away ends as before, also when it is changed on two computers at once. */
function ends({ from, away, computer, set, every, profiles }: Ending): Parameters<typeof ask>[0] {
  if (from && away) return { type: 'schedule-left', computer, set, take: false };
  return { type: 'schedule', names: [], every, set, ...(from ? { computer } : {}), was: { names: profiles.map(({ username }) => username), every } };
}

/** What can be done with all of one place. */
function PartDo({ schedule, view, share: { computer, name, here }, part: { set }, onChange, onComing, onEnd }: { schedule: ScheduleView; view: AppView; share: Share; part: Part; onChange: (set: Changed) => void; onComing: (left: readonly string[]) => void; onEnd: (set: Ending) => void }) {
  const { busy, others } = schedule;
  const { chosen } = view.engine;
  const thisOne = called();
  if (!set)
    return here && chosen?.left.length ? (
      <div className="share-do">
        <Button disabled={busy} onClick={() => onComing(chosen.left)}>
          바꾸기
        </Button>
      </div>
    ) : null;
  const plan = setOf(schedule, computer, here, set.number);
  const left = here ? undefined : others.find((one) => one.computer === computer && one.set === set.number && one.away);
  const one = plan ?? left;
  if (!one) return null;
  return (
    <div className="share-do">
      <Button disabled={busy} onClick={() => onEnd({ ...one, ...(here ? {} : { from: name }) })}>
        {here ? '그만 받기' : '지우기'}
      </Button>
      {left && (
        <Button disabled={busy || freeSet(schedule) === undefined} onClick={() => ask({ type: 'schedule-left', computer, set: left.set, take: true })}>
          {`${thisOne}${thisOne.endsWith('PC') ? '로' : '으로'} 가져오기`}
        </Button>
      )}
      {plan && (
        <Button disabled={busy} onClick={() => onChange({ ...plan, ...(here ? {} : { of: { computer, name } }) })}>
          바꾸기
        </Button>
      )}
    </div>
  );
}
