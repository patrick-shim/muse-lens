// The profiles that a computer collects from by itself, again and again. What the card shows is
// changed right there.
import { useState } from 'react';
import type { ChosenOfComputer } from '../../../../../server/generated/web-v1';
import { Button, Dialog, IconButton, Panel, Tag, profileLabel } from '../../../../../ui/src';
import { STATES, freeSet, placesOf, setOf, without, type Part, type Share } from '../../shared/schedule-words';
import type { AppView, ScheduleView } from '../../shared/view';
import { ask, platform } from '../parts/bridge';
import { say } from '../../shared/words/say';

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
      <Panel title={say('Profiles chosen on each computer')}>
        <div className="shares">
          {all.map((share) => (
            <section key={share.computer} aria-label={share.name}>
              <h3>
                <Tag tone={share.here ? 'select' : 'other'}>{share.name}</Tag>
                {(share.gone || share.quiet) && <Tag tone="warn">{share.gone ? say('Disconnected computer') : share.quiet}</Tag>}
              </h3>
              {share.parts.map((part) => (
                <div key={part.note} className="share">
                  <div className="share-head">
                    <b>{part.note}</b>
                    <span>
                      {say('{chosen}/{most}', { chosen: part.profiles.length, most: schedule.most })}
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
                      <li key={one.name} data-state={one.state === 'collecting' ? 'now' : one.state === 'ended' ? 'done' : undefined}>
                        {label(one.name)}
                        {one.state && <small>{STATES[one.state]}</small>}
                        {one.also.length > 0 && (
                          <Button className="share-twice" title={say('Choose where to take it out')} onClick={() => setTwice(one.name)}>
                            {say('Also on {computers}', { computers: one.also.join(', ') })}
                          </Button>
                        )}
                        {without(view, share, part, one.name) && <IconButton icon="x" label={say('Take {name} out: {place}', { name: label(one.name), place: part.note })} disabled={busy} onClick={() => takeOut(share, part, one.name)} />}
                      </li>
                    ))}
                  </ul>
                </div>
              ))}
              {share.here && !mine.length && <p className="sui-muted">{say('Put profiles into a set, and they are collected by themselves at the interval you choose. The app has to be running.')}</p>}
              {share.here && schedule.paused && mine.length > 0 && <p className="sui-muted">{say('It is paused. Until you start again, nothing is collected when it is due.')}</p>}
              {share.here && (
                <div className="share-do">
                  {mine.length > 0 && (schedule.paused || !['working', 'waiting'].includes(view.run.state)) && (
                    <Button onClick={() => ask({ type: schedule.paused ? 'resume' : 'pause' })}>{schedule.paused ? say('Start again') : say('Do not collect when due')}</Button>
                  )}
                  {free === undefined ? (
                    <small className="sui-muted">{say('A computer can have up to {sets} sets', { sets })}</small>
                  ) : (
                    <Button icon="calendar-clock" disabled={busy} onClick={() => onChange({ set: free, every: 'two_weeks', profiles: [] })}>
                      {mine.length ? say('Make another set') : say('Make a set')}
                    </Button>
                  )}
                </div>
              )}
            </section>
          ))}
        </div>
      </Panel>
      <Dialog open={ending !== undefined} title={ending?.from ? say('Delete set {number} of {computer}?', { computer: ending.from, number: ending.set }) : say('Stop collecting set {number}?', { number: ending?.set ?? '' })} onClose={() => setEnding(undefined)}>
        <p className="sui-muted">{say('Only this set goes away. The collected photos stay as they are, and these profiles are collected again with all others.')}</p>
        <Button
          tone="primary"
          disabled={busy}
          onClick={() => {
            if (ending) ask(ends(ending));
            setEnding(undefined);
          }}
        >
          {ending?.from ? say('Delete') : say('Stop collecting')}
        </Button>
      </Dialog>
      <Dialog open={twice !== undefined} title={say('Where should {name} be taken out?', { name: twice ? label(twice) : '' })} onClose={() => setTwice(undefined)}>
        <p className="sui-muted">{say('It is no longer collected only where you take it out. The collected photos stay as they are.')}</p>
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
                {say('Take out: {computer}, {place}', { computer: share.name, place: part.note })}
              </Button>
            ) : (
              <p key={share.computer + part.note} className="sui-muted">
                {say('{computer}, {place}: it can be taken out in the app on that computer.', { computer: share.name, place: part.note })}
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
  if (!set)
    return here && chosen?.left.length ? (
      <div className="share-do">
        <Button disabled={busy} onClick={() => onComing(chosen.left)}>
          {say('Change')}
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
        {here ? say('Stop collecting') : say('Delete')}
      </Button>
      {left && (
        <Button disabled={busy || freeSet(schedule) === undefined} onClick={() => ask({ type: 'schedule-left', computer, set: left.set, take: true })}>
          {platform() === 'windows' ? say('Move to this PC') : say('Move to this Mac')}
        </Button>
      )}
      {plan && (
        <Button disabled={busy} onClick={() => onChange({ ...plan, ...(here ? {} : { of: { computer, name } }) })}>
          {say('Change')}
        </Button>
      )}
    </div>
  );
}
