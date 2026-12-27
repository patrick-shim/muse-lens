import { useEffect, useRef, useState } from 'react';
import {
  Button,
  ChoiceCards,
  Dialog,
  Empty,
  Icon,
  IconButton,
  Notice,
  PageHead,
  Panel,
  SpeedList,
  Switch,
  TextField,
  ago,
  count,
  secondsPerPhoto,
  type Computer,
  situation,
} from '../../../../ui/src';
import type { CaptionComputer, CaptionMode, CaptionSetup, CaptionsView, Command } from '../shared/view';
import { ask, bridge } from './bridge';

/** A choice that is dragged is sent when the hand rests, and shown at once. */
function useSettled<T>(value: T, send: (value: T) => void): [T, (value: T) => void] {
  const [held, setHeld] = useState<{ value: T; before: string }>();
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const now = JSON.stringify(value);
  useEffect(() => {
    // The program has taken it, or something else changed it.
    if (held && now !== held.before) setHeld(undefined);
  }, [now, held]);
  useEffect(() => () => clearTimeout(timer.current), []);
  return [
    held ? held.value : value,
    (next) => {
      setHeld({ value: next, before: now });
      clearTimeout(timer.current);
      timer.current = setTimeout(() => {
        send(next);
        // Refused: it goes back to what it was.
        timer.current = setTimeout(() => setHeld(undefined), 5_000);
      }, 450);
    },
  ];
}

export function Captions({ captions, setup, connected }: { captions: CaptionsView | undefined; setup: CaptionSetup | undefined; connected: boolean }) {
  const place = bridge().platform === 'windows' ? '이 PC' : '이 Mac';
  const [open, setOpen] = useState<number>();
  const settled = !!captions || setup?.state === 'ready';
  useEffect(() => {
    // An Ollama that is started meanwhile is found without a press.
    if (!connected || settled) return;
    ask({ type: 'caption-refresh' });
    const timer = setInterval(() => ask({ type: 'caption-refresh' }), 15_000);
    return () => clearInterval(timer);
  }, [connected, settled]);
  useEffect(() => {
    if (!captions?.watch) return;
    ask({ type: 'caption-refresh' });
    const timer = setInterval(() => ask({ type: 'caption-refresh' }), 10_000);
    return () => clearInterval(timer);
  }, [captions?.watch]);
  if (!captions && connected && setup) return <First setup={setup} />;
  if (!captions)
    return (
      <main className="captions-page">
        <PageHead title="캡션은 어떤 컴퓨터가 쓸까요?" />
        <Panel>
          <Empty icon="sparkles" title={connected ? '캡션을 쓸 방법을 찾고 있습니다' : '서버에 연결하면 볼 수 있습니다'} />
        </Panel>
      </main>
    );
  return <Ready captions={captions} place={place} open={open} setOpen={setOpen} />;
}

/** The first setup: one press where all is there, and else what is missing. */
function First({ setup: { state, models } }: { setup: CaptionSetup }) {
  const [wish, setModel] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [other, setOther] = useState(false);
  const model = wish && models.includes(wish) ? wish : models[0];
  const run = (command: Command) => {
    setBusy(true);
    void bridge()
      .command(command)
      .finally(() => setBusy(false));
  };
  const words = state === 'ready' ? undefined : situation(state);
  return (
    <main className="captions-page">
      <PageHead title="캡션은 어떤 컴퓨터가 쓸까요?" lead="저장한 사진마다 무엇이 찍혔는지 AI가 짧은 글을 씁니다." />
      <Panel>
        <Empty icon={words ? 'server' : 'sparkles'} title={words?.title ?? '이 컴퓨터에서 바로 시작할 수 있습니다'}>
          <p>{words ? (words.youCan ?? words.doing) : '사진은 이 컴퓨터 밖으로 나가지 않습니다. 앱을 닫아도 남은 사진의 캡션을 이어서 씁니다.'}</p>
          {!words && models.length > 1 && (
            <label className="caption-model">
              <span>모델</span>
              <select value={model} onChange={(event) => setModel(event.target.value)}>
                {models.map((name, i) => (
                  <option key={name} value={name}>
                    {i === 0 ? `${name} (추천)` : name}
                  </option>
                ))}
              </select>
            </label>
          )}
          {!words && models.length === 1 && <p className="sui-small sui-muted">모델: {model}</p>}
          <div className="caption-first">
            {words ? (
              <Button tone="primary" icon="refresh-cw" disabled={busy} onClick={() => run({ type: 'caption-refresh' })}>
                {busy ? '찾는 중' : '다시 찾기'}
              </Button>
            ) : (
              <Button tone="primary" icon="sparkles" disabled={busy} onClick={() => model && run({ type: 'caption-setup', model })}>
                {busy ? '준비하는 중' : '캡션 시작하기'}
              </Button>
            )}
            {state !== 'captions_no_server' && (
              <Button icon="plus" disabled={busy} onClick={() => setOther(true)}>
                다른 컴퓨터로 시작하기
              </Button>
            )}
          </div>
        </Empty>
      </Panel>
      <Dialog open={other} title="컴퓨터 추가" onClose={() => setOther(false)}>
        {other && <Edit computer={NEW} locked={busy} onDone={() => setOther(false)} />}
      </Dialog>
    </main>
  );
}
const NEW: CaptionComputer = { slot: 0, name: '', detail: '', own: false, address: '', model: '', saved: false, removable: false, state: 'unknown', status: '' };

function Ready({ captions, place, open, setOpen }: { captions: CaptionsView; place: string; open: number | undefined; setOpen: (slot?: number) => void }) {
  const saved = captions.computers.filter((c) => c.saved);
  const free = captions.computers.find((c) => !c.saved);
  const { mode } = captions;
  const byPlace = [...saved].sort((a, b) => (a.place ?? 9) - (b.place ?? 9) || a.slot - b.slot).map((c) => String(c.slot));
  const choose = (next: CaptionMode, order: string[]) => ask({ type: 'caption-choice', mode: next, order: next === 'chosen' ? order.map(Number) : [] });
  const [order, setOrder] = useSettled(byPlace, (ids) => choose('chosen', ids.filter((id) => mode !== 'chosen' || used.has(id))));
  const used = new Set(saved.filter((c) => c.state !== 'left_out').map((c) => String(c.slot)));
  const slowest = Math.max(0, ...saved.map((c) => c.seconds ?? 0));
  const scale = Math.max(10, Math.ceil((slowest * 1.2) / 5) * 5, captions.limit === null ? 0 : captions.limit + 2);
  const [limit, setLimit] = useSettled(captions.limit ?? scale, (seconds) => ask({ type: 'caption-limit', seconds: seconds >= scale ? null : seconds }));
  const rows: Computer[] = order.flatMap((id) => {
    const c = saved.find((other) => String(other.slot) === id);
    if (!c) return [];
    return [
      {
        id,
        name: c.name,
        detail: c.detail,
        icon: c.own ? 'laptop' : /서버|server|docker|nas/i.test(c.name) ? 'server' : 'monitor',
        seconds: c.seconds,
        state: c.state,
        photo: captions.now?.slot === c.slot ? captions.now.src : undefined,
        note: c.status,
        end: (
          <>
            {mode === 'chosen' && (
              <Switch
                label={`${c.name} 쓰기`}
                checked={used.has(id)}
                disabled={used.has(id) && used.size === 1}
                onChange={(on) => choose('chosen', order.filter((other) => (other === id ? on : used.has(other))))}
              />
            )}
            <IconButton icon="ellipsis" label={`${c.name} 바꾸기`} onClick={() => setOpen(c.slot)} />
          </>
        ),
      },
    ];
  });
  const editing = captions.computers.find((c) => c.slot === open);
  return (
    <main className="captions-page">
      <PageHead
        title="캡션은 어떤 컴퓨터가 쓸까요?"
        lead={saved.length ? `캡션을 쓸 수 있는 컴퓨터 ${count(saved.length)}대를 찾았습니다.` : '아직 캡션을 쓸 컴퓨터가 없습니다. 하나를 추가하면 저장한 사진에 캡션을 씁니다.'}
      >
        <Button icon="plus" disabled={captions.locked || !free} title={free ? undefined : '세 대까지 쓸 수 있습니다'} onClick={() => free && setOpen(free.slot)}>
          컴퓨터 추가
        </Button>
      </PageHead>
      {captions.off && <Notice title="자동 캡션이 꺼져 있습니다">컴퓨터를 저장하면 켜집니다.</Notice>}
      {captions.no_server && (
        <Notice tone="warn" icon="server" title={situation('captions_no_server').title}>
          {`${situation('captions_no_server').doing} ${situation('captions_no_server').youCan ?? ''}`}
        </Notice>
      )}
      {captions.stuck && !captions.no_server && (
        <Notice tone="warn" title="캡션을 쓸 수 있는 컴퓨터가 없습니다">
          컴퓨터가 켜져 있는지 확인해 주세요. 다시 닿으면 남은 캡션을 저절로 이어서 씁니다.
        </Notice>
      )}
      {mode && (
        <ChoiceCards<CaptionMode>
          label="캡션 컴퓨터 고르는 방법"
          value={mode}
          onChange={(next) => choose(next, order)}
          options={[
            { value: 'auto', icon: 'wand-sparkles', title: '알아서 고르기', text: `${place}을 먼저 쓰고, 느리면 다른 컴퓨터로 넘깁니다`.replace('PC을', 'PC를'), recommended: true },
            { value: 'own', icon: 'laptop', title: `${place}만 쓰기`, text: '느려도 다른 컴퓨터로 사진을 보내지 않습니다' },
            { value: 'chosen', icon: 'hand', title: '내가 고르기', text: '항상 정해 둔 컴퓨터만 씁니다' },
          ]}
        />
      )}
      {saved.length > 0 && (
        <Panel className="speeds">
          <p className="sui-small sui-muted">{mode ? '위에 있는 컴퓨터부터 씁니다. 끌어서 순서를 바꾸세요.' : '위에 있는 컴퓨터부터 씁니다.'}</p>
          <IconButton icon="refresh-cw" label="컴퓨터 다시 확인" disabled={captions.locked} onClick={() => ask({ type: 'caption-check' })} />
          <SpeedList
            computers={rows}
            scale={scale}
            limit={limit}
            limitText={(seconds) => (seconds >= scale ? '느려도 알아서 고르기' : `${seconds}초보다 느리면 넘기기`)}
            {...(captions.locked ? {} : { onLimit: setLimit })}
            {...(mode && !captions.locked ? { onOrder: setOrder } : {})}
          />
        </Panel>
      )}
      {captions.watch && saved.length > 0 && (
        <p className="promise">
          <span>
            <Icon name="check" />
          </span>
          {`${place}만 남으면 느려도 계속 쓰고, 쓸 컴퓨터가 없으면 멈췄다가 돌아왔을 때 이어서 씁니다.`}
        </p>
      )}
      <Written captions={captions} />
      <GivenUp captions={captions} />
      <Dialog open={!!editing} title={editing?.saved ? editing.name : '컴퓨터 추가'} onClose={() => setOpen()}>
        {editing && <Edit key={`${editing.slot} ${editing.saved}`} computer={editing} locked={captions.locked} onDone={() => setOpen()} />}
      </Dialog>
    </main>
  );
}

/** What was written last, and how much there still is. */
function Written({ captions: { waiting, today, last, now } }: { captions: CaptionsView }) {
  if (waiting === undefined && last.length === 0 && !now) return null;
  return (
    <Panel className="written">
      <div>
        <h2>쓴 캡션</h2>
        <dl>
          {waiting !== undefined && (
            <div>
              <dt>남은 사진</dt>
              <dd>{count(waiting)}장</dd>
            </div>
          )}
          {today !== undefined && (
            <div>
              <dt>오늘 쓴 캡션</dt>
              <dd>{count(today)}장</dd>
            </div>
          )}
        </dl>
      </div>
      <ul aria-label="마지막으로 쓴 캡션">
        {now && (
          <li data-now="">
            {now.src ? <img src={now.src} alt="" /> : <Icon name="sparkles" />}
            <div>
              <p>{now.text || '사진을 보는 중'}</p>
              <span>{now.computer}에서 쓰는 중</span>
            </div>
          </li>
        )}
        {last.map((entry) => (
          <li key={entry.id}>
            {entry.src ? <img src={entry.src} alt="" /> : <Icon name="sparkles" />}
            <div>
              <p title={entry.text}>{entry.text}</p>
              <span>
                {ago(new Date(entry.at))} · {entry.computer} · {secondsPerPhoto(entry.seconds)}
              </span>
            </div>
          </li>
        ))}
        {!now && last.length === 0 && <li className="sui-muted">아직 이 컴퓨터에서 쓴 캡션이 없습니다.</li>}
      </ul>
    </Panel>
  );
}

const FIRST = 6;

/** The photos that only the owner can help, each with its reason. */
function GivenUp({ captions: { given_up: photos, given_up_total: total, retrying } }: { captions: CaptionsView }) {
  const [all, setAll] = useState(false);
  if (total === 0) return null;
  return (
    <Panel className="written">
      <div>
        <h2>캡션을 쓰지 못한 사진</h2>
        <dl>
          <div>
            <dt>사진</dt>
            <dd>{count(total)}장</dd>
          </div>
        </dl>
        <p className="sui-small sui-muted">사진은 그대로 있습니다. 다른 사진의 캡션은 계속 씁니다.</p>
        <Button icon="refresh-cw" disabled={retrying} onClick={() => ask({ type: 'caption-retry', photos: null })}>
          {retrying ? '곧 다시 써 봅니다' : '모두 다시 써 보기'}
        </Button>
      </div>
      <ul aria-label="캡션을 쓰지 못한 사진">
        {(all ? photos : photos.slice(0, FIRST)).map((photo) => (
          <li key={photo.id}>
            {photo.src ? <img src={photo.src} alt="" /> : <Icon name="images" />}
            <div>
              <p title={photo.text || undefined}>{photo.reason}</p>
              <span>
                사진 {photo.id} · {ago(new Date(photo.at))}
              </span>
            </div>
            <IconButton icon="refresh-cw" label={`사진 ${photo.id} 다시 써 보기`} disabled={retrying} onClick={() => ask({ type: 'caption-retry', photos: [photo.id] })} />
          </li>
        ))}
        {!all && photos.length > FIRST && (
          <li>
            <Button onClick={() => setAll(true)}>{count(photos.length - FIRST)}장 더 보기</Button>
          </li>
        )}
      </ul>
    </Panel>
  );
}

function Edit({ computer, locked, onDone }: { computer: CaptionComputer; locked: boolean; onDone: () => void }) {
  const [name, setName] = useState(computer.saved && computer.name !== computer.address ? computer.name : '');
  const [address, setAddress] = useState(computer.address);
  const [model, setModel] = useState(computer.model);
  const complete = /^https?:\/\/\S+$/.test(address.trim()) && /^\S{1,128}$/.test(model.trim());
  const moved = address.trim() !== computer.address || model.trim() !== computer.model;
  const send = (command: Command) => ask(command);
  return (
    <form
      className="enroll"
      onSubmit={(event) => {
        event.preventDefault();
        const to = address.trim();
        if (moved || !computer.saved) send({ type: 'caption-save', slot: computer.slot, address: to, model: model.trim() });
        if (name.trim() && name.trim() !== computer.name) send({ type: 'caption-name', address: to.replace(/\/+$/, ''), name: name.trim() });
        onDone();
      }}
    >
      <p className="sui-muted">저장하면 캡션을 쓸 원본 사진을 여기 적은 컴퓨터로 보냅니다. 직접 관리하는 컴퓨터만 넣어 주세요.</p>
      {computer.saved && computer.status && <p className="sui-small sui-muted">지금 상태: {computer.status}</p>}
      <TextField label="이름" note="알아보기 쉬운 이름이면 됩니다. 예: 서재 PC" maxLength={40} value={name} onChange={(e) => setName(e.target.value)} />
      <TextField label="주소" value={address} placeholder="http://127.0.0.1:11434" autoComplete="off" spellCheck={false} onChange={(e) => setAddress(e.target.value)} />
      <TextField label="모델" value={model} autoComplete="off" spellCheck={false} onChange={(e) => setModel(e.target.value)} />
      <div className="enroll-end">
        {computer.removable && (
          <Button
            tone="danger"
            disabled={locked}
            onClick={() => {
              send({ type: 'caption-remove', slot: computer.slot });
              onDone();
            }}
          >
            목록에서 빼기
          </Button>
        )}
        <Button tone="primary" type="submit" disabled={!complete || locked}>
          {computer.saved && !moved ? '저장' : '저장하고 사진 보내기 허락'}
        </Button>
      </div>
    </form>
  );
}
