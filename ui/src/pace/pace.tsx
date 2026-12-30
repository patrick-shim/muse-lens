// The limit of a day, what was counted for it and the hours of collecting. The server holds them
// for all computers, so the app and the pages of the server show the same.
import { useState } from 'react';
import type { HoursState, SpeedChange } from '../../../server/generated/web-v1';
import { Button, IconButton, Segmented, Select, Switch, TimeField } from '../parts/controls';
import { count } from '../words/format';
import { Dialog, SettingRow } from '../parts/layout';
import { SPEEDS, countedNote, hoursNote, writtenTime, speedNote, zoneName, type Pace } from '../words/pace-words';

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
function Hours({ hours, busy, onChange }: { hours: HoursState; busy: boolean; onChange: Change }) {
  const [draft, setDraft] = useState<Window[]>();
  const [until, setUntil] = useState('');
  const change = (at: number, next: Partial<Window>) => setDraft(draft?.map((w, i) => (i === at ? { ...w, ...next } : w)));
  const last = draft?.at(-1)?.to ?? 0;
  const free = hours.free_until !== undefined;
  return (
    <>
      <SettingRow title="받는 시간" note={hoursNote(hours)}>
        {hours.on && (
          <Button disabled={busy} onClick={() => setDraft([...hours.windows])}>
            시간 바꾸기
          </Button>
        )}
        <Switch label="정한 시간에만 받기" checked={hours.on} onChange={(on) => onChange({ hours: { on } })} />
      </SettingRow>
      <Dialog open={draft !== undefined} title="받는 시간" onClose={() => setDraft(undefined)}>
        <p className="sui-muted">{zoneName(hours.zone)}입니다. 하루에 받는 양을 시간의 길이만큼 나누어 받습니다. 나머지 시간에는 인스타그램에 아무것도 요청하지 않습니다. 자정을 넘길 때는 00:00~02:00와 22:00~24:00처럼 둘로 나눕니다.</p>
        {draft?.map((window, at) => (
          <div key={at} className="sui-hours">
            <Time label={`${at + 1}번째 시작`} value={window.from} from={at ? draft[at - 1]!.to + STEP : 0} to={window.to - STEP} onChange={(from) => change(at, { from })} />
            <span>~</span>
            <Time label={`${at + 1}번째 끝`} value={window.to} from={window.from + STEP} to={at + 1 < draft.length ? draft[at + 1]!.from - STEP : 1440} onChange={(to) => change(at, { to })} />
            {draft.length > 1 && (
              <IconButton icon="x" label={`${at + 1}번째 시간 지우기`} onClick={() => setDraft(draft.filter((_, i) => i !== at))} />
            )}
          </div>
        ))}
        {draft && draft.length < 6 && last <= 1440 - 2 * STEP && (
          <Button icon="plus" onClick={() => setDraft([...draft, { from: last + STEP, to: Math.min(1440, last + 3 * STEP) }])}>
            시간 더하기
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
          저장
        </Button>
        <div>
          <strong>이때까지는 쉬지 않고 받기</strong>
          <p className="sui-muted">작업하는 날처럼 잠시만 시간을 지키지 않을 때 씁니다. 최대 2주입니다.</p>
        </div>
        <div className="sui-hours">
          {free ? (
            <Button disabled={busy} onClick={() => onChange({ free: 'end' })}>
              다시 시간 지키기
            </Button>
          ) : (
            <>
              <TimeField label="쉬지 않고 받을 마지막 때" value={until} onChange={setUntil} />
              <Button disabled={busy || writtenTime(until) === undefined} onClick={() => onChange({ free: { until: new Date(writtenTime(until)!).toISOString() } })}>
                정하기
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
    <SettingRow title="오늘 센 수" note={countedNote(counted)}>
      <Button disabled={busy} onClick={() => setAsked(true)}>
        다시 세기
      </Button>
      <Dialog
        open={asked}
        title="오늘 센 수를 0으로 돌릴까요?"
        onClose={() => setAsked(false)}
        footer={
          <>
            <Button onClick={() => setAsked(false)}>그대로 두기</Button>
            <Button
              tone="primary"
              disabled={busy}
              onClick={() => {
                onChange({ count: 'anew' });
                setAsked(false);
              }}
            >
              0부터 다시 세기
            </Button>
          </>
        }
      >
        <p>모든 컴퓨터가 하루 한도를 처음부터 다시 씁니다. 하루에 더 많이 열수록 인스타그램이 요청을 막기 쉽습니다.</p>
        <p className="sui-muted">한 시간 한도와, 요청이 막힌 뒤의 대기와 느려짐은 그대로입니다.</p>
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
      <SettingRow title="하루 한도" note={speedNote(pace)}>
        <Segmented label="하루 한도" value={pace.speed} onChange={(speed) => onChange({ speed })} options={options} />
        {pace.hours?.day_free_until && (
          <Button disabled={busy} onClick={() => onChange({ day: 'end' })}>
            하루 한도 다시 지키기
          </Button>
        )}
      </SettingRow>
      {pace.counted && <Counted counted={pace.counted} busy={busy} onChange={onChange} />}
      {pace.hours && <Hours hours={pace.hours} busy={busy} onChange={onChange} />}
    </>
  );
}
