import { useState } from 'react';
import {
  Button,
  ChoiceCards,
  Dialog,
  Empty,
  Facts,
  Icon,
  IconButton,
  Notice,
  PageHead,
  Panel,
  Photo,
  Select,
  SpeedList,
  Switch,
  TextField,
  ago,
  count,
  secondsPerPhoto,
  type Computer,
  situation,
} from '../../../../../ui/src';
import { APP_SETTINGS } from '../../../../../server/generated/app-settings';
import type { CaptionComputer, CaptionMode, CaptionOffer, CaptionSetup, CaptionsView, Command } from '../../shared/view';
import { ask, here } from '../parts/bridge';
import { useCaptionNews, useCommand, useSettled } from '../parts/hooks';

type Offers = readonly CaptionOffer[];

export function Captions({ captions, setup, offers = [], connected }: { captions: CaptionsView | undefined; setup: CaptionSetup | undefined; offers?: Offers | undefined; connected: boolean }) {
  const place = here();
  const [open, setOpen] = useState<number>();
  useCaptionNews(captions, setup, connected);
  if (!captions && connected && setup) return <First setup={setup} offers={offers} />;
  if (!captions)
    return (
      <main className="captions-page" data-screen="">
        <PageHead title="캡션은 어떤 컴퓨터가 쓸까요?" />
        <Panel>
          <Empty icon="sparkles" title={connected ? '캡션을 쓸 방법을 찾고 있습니다' : '서버에 연결하면 볼 수 있습니다'} />
        </Panel>
      </main>
    );
  return <Ready captions={captions} offers={offers} place={place} open={open} setOpen={setOpen} />;
}

/** Computers that another app or the command line put into the setting. Photos go there once this is pressed. */
function Offered({ offers, locked }: { offers: Offers; locked: boolean }) {
  return offers.map(({ name, address, model, changed }) => {
    // The name of this computer is left out, as it is another one in each app.
    const called = name || (/^https?:\/\/(127\.0\.0\.1|\[::1\])[:/]/.test(address) ? here() : address);
    return (
      <Notice
        key={address}
        icon="monitor"
        title={changed ? `캡션에 다른 모델을 쓸까요? (${called})` : `이 컴퓨터도 캡션에 쓸까요? (${called})`}
        actions={
          <>
            <Button tone="primary" disabled={locked} onClick={() => ask({ type: 'caption-accept', address, model })}>
              {changed ? '이 모델 쓰기' : '쓰고 사진 보내기 허락'}
            </Button>
            <Button disabled={locked} onClick={() => ask({ type: 'caption-decline', address })}>
              쓰지 않기
            </Button>
          </>
        }
      >
        {`서버의 설정에 있습니다. ${changed ? '그때까지 지금 모델을 계속 씁니다.' : '허락하기 전에는 사진을 보내지 않습니다.'} 주소 ${address}, 모델 ${model}`}
      </Notice>
    );
  });
}

/** The first setup: one press where all is there, and else what is missing. */
function First({ setup: { state, models }, offers }: { setup: CaptionSetup; offers: Offers }) {
  const [wish, setModel] = useState<string>();
  const { busy, run } = useCommand();
  const [other, setOther] = useState(false);
  const model = wish && models.includes(wish) ? wish : models[0];
  const words = state === 'ready' ? undefined : situation(state);
  return (
    <main className="captions-page" data-screen="">
      <PageHead title="캡션은 어떤 컴퓨터가 쓸까요?" lead="저장한 사진마다 무엇이 찍혔는지 AI가 짧은 글을 씁니다." />
      <Offered offers={offers} locked={busy} />
      <Panel>
        <Empty icon={words ? 'server' : 'sparkles'} title={words?.title ?? '이 컴퓨터에서 바로 시작할 수 있습니다'}>
          <p>{words ? (words.youCan ?? words.doing) : '사진은 이 컴퓨터 밖으로 나가지 않습니다. 앱을 닫아도 남은 사진의 캡션을 이어서 씁니다.'}</p>
          {!words && models.length > 1 && (
            <Select label="모델" value={model ?? models[0]!} onChange={setModel} options={models.map((name, i) => ({ value: name, label: i === 0 ? `${name} (추천)` : name }))} />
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
            {state !== 'captions_no_server' && state !== 'files_unreadable' && (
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

function Ready({ captions, offers, place, open, setOpen }: { captions: CaptionsView; offers: Offers; place: string; open: number | undefined; setOpen: (slot?: number) => void }) {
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
    <main className="captions-page" data-screen="">
      <PageHead
        title="캡션은 어떤 컴퓨터가 쓸까요?"
        lead={saved.length ? `캡션을 쓸 수 있는 컴퓨터 ${count(saved.length)}대를 찾았습니다.${free ? '' : ' 세 대까지 쓸 수 있어 더 추가하려면 하나를 빼 주세요.'}` : '아직 캡션을 쓸 컴퓨터가 없습니다. 하나를 추가하면 저장한 사진에 캡션을 씁니다.'}
      >
        <Button icon="plus" disabled={captions.locked || !free} title={free ? undefined : '세 대까지 쓸 수 있습니다'} onClick={() => free && setOpen(free.slot)}>
          컴퓨터 추가
        </Button>
      </PageHead>
      <Offered offers={offers} locked={captions.locked} />
      {captions.no_server && (
        <Notice tone="warn" icon="server" title={situation(captions.no_server).title}>
          {`${situation(captions.no_server).doing} ${situation(captions.no_server).youCan ?? ''}`}
        </Notice>
      )}
      {captions.stuck && !captions.no_server && (
        <Notice tone="warn" title="캡션을 쓸 수 있는 컴퓨터가 없습니다">
          컴퓨터가 켜져 있는지 확인해 주세요. 다시 닿으면 남은 캡션을 저절로 이어서 씁니다.
        </Notice>
      )}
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
      {saved.length > 0 && (
        <Panel className="speeds">
          <p className="sui-small sui-muted">
            {saved.length > 1 ? '위에 있는 컴퓨터부터 씁니다. 끌어서 순서를 바꾸세요.' : '컴퓨터를 더 추가하면 쓰는 순서를 정할 수 있습니다.'}
          </p>
          <IconButton icon="refresh-cw" label="컴퓨터 다시 확인" disabled={captions.locked} onClick={() => ask({ type: 'caption-check' })} />
          <SpeedList
            computers={rows}
            scale={scale}
            limit={limit}
            limitText={(seconds) => (seconds >= scale ? '느려도 알아서 고르기' : `${seconds}초보다 느리면 넘기기`)}
            {...(captions.locked ? {} : { onLimit: setLimit })}
            {...(captions.locked ? {} : { onOrder: setOrder })}
          />
        </Panel>
      )}
      {saved.length > 0 && (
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
        <Facts
          way="numbers"
          facts={[
            ...(waiting === undefined ? [] : [{ label: '남은 사진', value: `${count(waiting)}장` }]),
            ...(today === undefined ? [] : [{ label: '오늘 쓴 캡션', value: `${count(today)}장` }]),
          ]}
        />
      </div>
      <ul aria-label="마지막으로 쓴 캡션">
        {now && (
          <li data-now="">
            <Photo src={now.src} icon="sparkles" />
            <div>
              <p>{now.text || '사진을 보는 중'}</p>
              <span>{now.computer}에서 쓰는 중</span>
            </div>
          </li>
        )}
        {last.map((entry) => (
          <li key={entry.id}>
            <Photo src={entry.src} icon="sparkles" />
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
        <Facts way="numbers" facts={[{ label: '사진', value: `${count(total)}장` }]} />
        <p className="sui-small sui-muted">사진은 그대로 있습니다. 다른 사진의 캡션은 계속 씁니다.</p>
        <Button icon="refresh-cw" disabled={retrying} onClick={() => ask({ type: 'caption-retry', photos: null })}>
          {retrying ? '곧 다시 써 봅니다' : '모두 다시 써 보기'}
        </Button>
      </div>
      <ul aria-label="캡션을 쓰지 못한 사진">
        {(all ? photos : photos.slice(0, FIRST)).map((photo) => (
          <li key={photo.id}>
            <Photo src={photo.src} />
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
      <TextField label="주소" value={address} placeholder={APP_SETTINGS.ollama_address.default} autoComplete="off" spellCheck={false} onChange={(e) => setAddress(e.target.value)} />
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
