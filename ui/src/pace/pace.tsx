// The limit of a day, what was counted for it and the hours of collecting. The server holds them
// for all computers, so the app and the pages of the server show the same.
import { useState } from 'react';
import type { HoursState, SpeedChange } from '../../../server/generated/web-v1';
import { Button, IconButton, Segmented, Select, Switch, TimeField } from '../parts/controls';
import { count } from '../words/format';
import { Dialog, SettingRow } from '../parts/layout';
import { say } from '../words/say';
import { SPEEDS, countedNote, developingNote, hoursNote, writtenTime, speedNote, zoneName, type Pace } from '../words/pace-words';

type Change = (change: SpeedChange) => void;
type Window = HoursState['windows'][number];
const STEP = 30;
const clock = (minutes: number) => `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`;
const TIMES = Array.from({ length: 1440 / STEP + 1 }, (_, i) => i * STEP);

function Time({ label, value, from, to, onChange }: { label: string; value: number; from: number; to: number; onChange: (value: number) => void }) {
  const offered = TIMES.filter((time) => time >= from && time <= to);
  // A time from the command line may lie between two of them.
  const times = offered.includes(value) ? offered : [...offered, value].sort((a, b) => a - b);
  return <Select hideLabel label={label} value={value} onChange={onChange} options={times.map((time) => ({ value: time, label: clock(time) }))} />;
}

/** In which hours of the day is collected. */
function Hours({ hours, developing, busy, onChange }: { hours: HoursState; /** It sets them aside by itself. */ developing: boolean; busy: boolean; onChange: Change }) {
  const [draft, setDraft] = useState<Window[]>();
  const [until, setUntil] = useState('');
  const change = (at: number, next: Partial<Window>) => setDraft(draft?.map((w, i) => (i === at ? { ...w, ...next } : w)));
  const last = draft?.at(-1)?.to ?? 0;
  const free = hours.free_until !== undefined && !developing;
  return (
    <>
      <SettingRow title={say('Collecting hours')} note={hoursNote(hours)}>
        {hours.on && (
          <Button disabled={busy} onClick={() => setDraft([...hours.windows])}>
            {say('Change hours')}
          </Button>
        )}
        <Switch label={say('Collect only at set hours')} checked={hours.on} onChange={(on) => onChange({ hours: { on } })} />
      </SettingRow>
      <Dialog open={draft !== undefined} title={say('Collecting hours')} onClose={() => setDraft(undefined)}>
        <p className="sui-muted">{say('Times are in {zone}. The posts of a day are spread over these hours by their length. Nothing is asked of Instagram at other times. For hours past midnight, enter two parts such as 00:00~02:00 and 22:00~24:00.', { zone: zoneName(hours.zone) })}</p>
        {draft?.map((window, at) => (
          <div key={at} className="sui-hours">
            <Time label={say('Start {number}', { number: at + 1 })} value={window.from} from={at ? draft[at - 1]!.to + STEP : 0} to={window.to - STEP} onChange={(from) => change(at, { from })} />
            <span>~</span>
            <Time label={say('End {number}', { number: at + 1 })} value={window.to} from={window.from + STEP} to={at + 1 < draft.length ? draft[at + 1]!.from - STEP : 1440} onChange={(to) => change(at, { to })} />
            {draft.length > 1 && (
              <IconButton icon="x" label={say('Remove hours {number}', { number: at + 1 })} onClick={() => setDraft(draft.filter((_, i) => i !== at))} />
            )}
          </div>
        ))}
        {draft && draft.length < 6 && last <= 1440 - 2 * STEP && (
          <Button icon="plus" onClick={() => setDraft([...draft, { from: last + STEP, to: Math.min(1440, last + 3 * STEP) }])}>
            {say('Add hours')}
          </Button>
        )}
        <Button
          tone="primary"
          disabled={busy}
          onClick={() => {
            if (draft) onChange({ hours: { on: true, windows: draft } });
            setDraft(undefined);
          }}
        >
          {say('Save')}
        </Button>
        <div>
          <strong>{say('Collect without rest until')}</strong>
          <p className="sui-muted">{say('For a time when the hours should not count, such as a busy day. Up to 2 weeks.')}</p>
        </div>
        <div className="sui-hours">
          {free ? (
            <Button disabled={busy} onClick={() => onChange({ free: 'end' })}>
              {say('Keep the hours again')}
            </Button>
          ) : (
            <>
              <TimeField label={say('End of collecting without rest')} value={until} onChange={setUntil} />
              <Button disabled={busy || writtenTime(until) === undefined} onClick={() => onChange({ free: { until: new Date(writtenTime(until)!).toISOString() } })}>
                {say('Set')}
              </Button>
            </>
          )}
        </div>
      </Dialog>
    </>
  );
}

/** Asked once more, as Instagram counts on. */
function Counted({ counted, busy, onChange }: { counted: NonNullable<Pace['counted']>; busy: boolean; onChange: Change }) {
  const [asked, setAsked] = useState(false);
  return (
    <SettingRow title={say('Counted today')} note={countedNote(counted)}>
      <Button disabled={busy} onClick={() => setAsked(true)}>
        {say('Count again')}
      </Button>
      <Dialog
        open={asked}
        title={say('Set today\'s count back to 0?')}
        onClose={() => setAsked(false)}
        footer={
          <>
            <Button onClick={() => setAsked(false)}>{say('Leave it')}</Button>
            <Button
              tone="primary"
              disabled={busy}
              onClick={() => {
                onChange({ count: 'anew' });
                setAsked(false);
              }}
            >
              {say('Count again from 0')}
            </Button>
          </>
        }
      >
        <p>{say('All computers can use the whole daily limit again. The more posts are opened in a day, the more likely Instagram refuses requests.')}</p>
        <p className="sui-muted">{say('The hourly limit, and the rest and slowdown after refused requests, stay as they are.')}</p>
      </Dialog>
    </SettingRow>
  );
}

/** Only on the pages of the server, for whoever tries something out. Asked once more, as it is the owner's own account. */
export function DeveloperMode({ pace, busy, onChange }: { pace: Pace; busy: boolean; onChange: Change }) {
  const [asked, setAsked] = useState(false);
  const on = developingNote(pace);
  return (
    <SettingRow title={say('Developer mode')} note={on ?? say('To try things out: 2 hours without collecting hours, daily limit and rests. Then it turns off by itself.')}>
      <Switch label={say('Developer mode')} checked={on !== undefined} disabled={busy} onChange={(next) => (next ? setAsked(true) : onChange({ developing: 'end' }))} />
      <Dialog
        open={asked}
        title={say('Turn on developer mode for 2 hours?')}
        onClose={() => setAsked(false)}
        footer={
          <>
            <Button onClick={() => setAsked(false)}>{say('Leave it off')}</Button>
            <Button
              tone="primary"
              disabled={busy}
              onClick={() => {
                onChange({ developing: 'begin' });
                setAsked(false);
              }}
            >
              {say('Turn on')}
            </Button>
          </>
        }
      >
        <p>{say('All computers collect without collecting hours, daily limit and rests. Instagram refuses requests more easily then, and after that nothing is collected for 8 hours or longer.')}</p>
        <p className="sui-muted">{say('The hourly limit stays, and refused requests end it at once. Everything is counted, so a day that is full afterwards waits as always.')}</p>
      </Dialog>
    </SettingRow>
  );
}

export function PaceSettings({ pace, busy, onChange }: { pace: Pace; busy: boolean; onChange: Change }) {
  const options = SPEEDS.map(({ value, label }) => {
    const offer = pace.offers.find(({ speed }) => speed === value);
    return { value, label: offer ? `${label} ${count(offer.posts_a_day)}` : label };
  });
  return (
    <>
      <SettingRow title={say('Daily limit')} note={speedNote(pace)}>
        <Segmented label={say('Daily limit')} value={pace.speed} onChange={(speed) => onChange({ speed })} options={options} />
        {pace.hours?.day_free_until && !pace.developing && (
          <Button disabled={busy} onClick={() => onChange({ day: 'end' })}>
            {say('Keep the daily limit again')}
          </Button>
        )}
      </SettingRow>
      {pace.counted && <Counted counted={pace.counted} busy={busy} onChange={onChange} />}
      {pace.hours && <Hours hours={pace.hours} developing={!!pace.developing} busy={busy} onChange={onChange} />}
    </>
  );
}
