import { useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import { Button, Dialog, Icon, Notice, PageHead, Panel, Segmented, SettingRow, Status, Switch, TextField, count } from '../../../../ui/src';
import type { AppView, ChoiceView, EngineView } from '../shared/view';
import { PHOTO_CHOICES, SPEEDS, speedNote } from '../shared/presentation';
import { ask, bridge } from './bridge';
import { PhotoLine } from './PhotoLine';
import { VersionFacts } from './Version';

const CONNECTION = {
  connected: ['ok', '연결됨'],
  checking: ['off', '확인하는 중'],
  problem: ['warn', '닿지 않음'],
  unread: ['warn', '답을 읽지 못함'],
  needs_code: ['warn', '연결하지 않음'],
} as const;

export function Settings({ view, onCollect }: { view: AppView; /** The sign-in is on the collect screen. */ onCollect: () => void }) {
  const { engine, choice, trial } = view;
  const [open, setOpen] = useState<'server' | 'instagram' | 'update'>();
  const [more, setMore] = useState(false);
  const [drawing, setDrawing] = useState(false);
  const [tone, words] = CONNECTION[engine.connection];
  const mac = bridge().platform !== 'windows';
  if (drawing && choice) return <PhotoLine choice={choice} trial={trial} onBack={() => setDrawing(false)} />;
  return (
    <main className="settings-page">
      {choice ? <PageHead title="어떤 사진을 받을까요?" lead="선을 끌어 받을 사진을 고르세요. 아래는 최근 사진으로 보여주는 예입니다. 모든 컴퓨터에 똑같이 적용됩니다." /> : <PageHead title="설정" lead="아무것도 바꾸지 않아도 잘 동작합니다." />}
      {engine.connection === 'needs_code' && (
        <Panel title="서버 연결">
          <Enroll engine={engine} />
        </Panel>
      )}
      {choice && <Choice view={choice} onDraw={() => setDrawing(true)} />}
      <div className="settings-pair">
        <Panel title="앱 동작">
          {view.speed && (
            <SettingRow title="수집 속도" note={speedNote(view.speed)}>
              <Segmented label="수집 속도" value={view.speed.speed} onChange={(speed) => ask({ type: 'speed', speed })} options={SPEEDS} />
            </SettingRow>
          )}
          <SettingRow title={mac ? 'Mac을 켜면 자동으로 이어서 수집' : 'PC를 켜면 자동으로 이어서 수집'}>
            <Switch label="켜면 자동으로 이어서 수집" checked={view.settings.autoResume} onChange={(on) => ask({ type: 'auto-resume', on })} />
          </SettingRow>
          <SettingRow title="수집이 끝나면 알림 받기">
            <Switch label="수집이 끝나면 알림 받기" checked={view.settings.notify} onChange={(on) => ask({ type: 'notify', on })} />
          </SettingRow>
          <SettingRow title="메뉴 아래 전광판 보기">
            <Switch label="메뉴 아래 전광판 보기" checked={view.settings.ticker} onChange={(on) => ask({ type: 'ticker', on })} />
          </SettingRow>
          <SettingRow title="화면 모양">
            <Segmented
              label="화면 모양"
              value={view.settings.theme}
              onChange={(theme) => ask({ type: 'theme', theme })}
              options={[
                { value: 'system', label: '시스템' },
                { value: 'light', label: '밝게' },
                { value: 'dark', label: '어둡게' },
              ]}
            />
          </SettingRow>
        </Panel>
        <Panel title="연결">
          <LinkRow title="서버" onClick={() => setOpen('server')}>
            <Status tone={tone}>{words}</Status>
          </LinkRow>
          <LinkRow title="인스타그램" onClick={() => setOpen('instagram')}>
            {view.signedIn === undefined ? <span>확인하는 중</span> : <Status tone={view.signedIn ? 'ok' : 'warn'}>{view.signedIn ? '로그인됨' : '로그인 필요'}</Status>}
          </LinkRow>
          <LinkRow title="버전과 업데이트" onClick={() => setOpen('update')}>
            <span>{view.update?.title ?? `${view.version} 버전을 쓰고 있습니다`}</span>
          </LinkRow>
        </Panel>
      </div>
      <div className="more">
        <button aria-expanded={more} onClick={() => setMore(!more)}>
          <Icon name={more ? 'chevron-down' : 'chevron-right'} />
          세부 설정
        </button>
        <span className="sui-small sui-faint">보통은 바꿀 필요가 없습니다</span>
      </div>
      {more && (
        <div className="settings-pair">
          <Panel>
            <SettingRow title="저장한 사진" note="서버의 갤러리를 브라우저로 엽니다.">
              <Button icon="external-link" onClick={() => ask({ type: 'gallery' })}>
                갤러리 열기
              </Button>
            </SettingRow>
          </Panel>
        </div>
      )}

      <Dialog open={open === 'server'} title="서버" onClose={() => setOpen(undefined)}>
        {engine.connection === 'needs_code' ? (
          <Enroll engine={engine} />
        ) : (
          <>
            <SettingRow title="상태">
              <Status tone={tone}>{words}</Status>
            </SettingRow>
            <p className="sui-muted">서버는 프로필을 관리하고, 받은 사진을 NAS에 저장합니다.</p>
            <Button icon="refresh-cw" disabled={engine.connection === 'checking'} onClick={() => ask({ type: 'check-connection' })}>
              다시 확인
            </Button>
          </>
        )}
      </Dialog>
      <Dialog open={open === 'instagram'} title="인스타그램" onClose={() => setOpen(undefined)}>
        <p className="sui-muted">내 계정으로 로그인한 상태로 사진을 봅니다. 로그인은 이 컴퓨터에만 있습니다.</p>
        <SettingRow title={view.signedIn ? '다른 계정으로 로그인' : '로그인'} note={view.signedIn ? '지금 계정에서 로그아웃하고 로그인 화면을 엽니다.' : '로그인 화면을 엽니다.'}>
          <Button
            icon="user-round"
            disabled={view.run.state === 'working' || view.run.state === 'waiting'}
            onClick={() => {
              ask({ type: 'switch-account' });
              setOpen(undefined);
              onCollect();
            }}
          >
            {view.signedIn ? '계정 바꾸기' : '로그인하기'}
          </Button>
        </SettingRow>
        {(view.run.state === 'working' || view.run.state === 'waiting') && <p className="sui-small sui-muted">받는 중에는 바꿀 수 없습니다. 먼저 일시정지해 주세요.</p>}
      </Dialog>
      <Dialog open={open === 'update'} title="버전과 업데이트" onClose={() => setOpen(undefined)}>
        <VersionFacts view={view} />
      </Dialog>
    </main>
  );
}

function LinkRow({ title, onClick, children }: { title: string; onClick: () => void; children: ReactNode }) {
  return (
    <button className="link-row" onClick={onClick}>
      {title}
      <span className="sui-small sui-muted">{children}</span>
      <Icon name="chevron-right" />
    </button>
  );
}

const GAP = 14;

/** Which photos are saved: two answers, or the line between the photos dragged from one to the other. */
function Choice({ view: { choice, busy, note, examples, judged }, onDraw }: { view: ChoiceView; onDraw: () => void }) {
  const row = useRef<HTMLDivElement>(null);
  /** Before which photo the line stands for each answer. */
  const cut = {
    any_trace: examples.filter((e) => e.strictest === undefined).length,
    person: examples.filter((e) => e.strictest !== 'person').length,
  };
  // A few photos stay small, and there is room behind the line for those that are saved.
  const places = Math.max(6, examples.length + (cut.person === examples.length ? 1 : 0));
  const [pulled, setPulled] = useState<number>();
  const at = pulled ?? cut[choice];
  const nearest = (place: number) => (Math.abs(place - cut.any_trace) <= Math.abs(place - cut.person) ? 'any_trace' : 'person');
  const pull = (event: PointerEvent) => {
    const box = row.current!.getBoundingClientRect();
    const place = ((event.clientX - box.left + GAP / 2) / (box.width + GAP)) * places;
    setPulled(Math.min(cut.person, Math.max(cut.any_trace, place)));
  };
  const left = `calc((100% + ${GAP}px) / ${places} * ${at} - ${GAP / 2}px)`;
  const preview = pulled === undefined ? choice : nearest(pulled);
  const choose = (next: 'any_trace' | 'person') => next !== choice && ask({ type: 'photo-choice', choice: next });
  return (
    <Panel className="choice" aria-busy={busy}>
      <div className="choice-head">
        <Segmented label="받을 사진" value={preview} onChange={choose} options={PHOTO_CHOICES} />
        {judged.all > 0 && (
          <b>
            최근 {count(judged.all)}장 중 {count(judged[preview])}장을 받습니다
          </b>
        )}
      </div>
      {note && (
        <p className="choice-note" role="status">
          <Icon name="clock" /> {note}
        </p>
      )}
      {examples.length === 0 ? (
        <p className="choice-none sui-muted">사진을 받기 시작하면 확인한 사진이 여기에 예로 보입니다.</p>
      ) : (
        <>
          <div className="choice-row" ref={row} style={{ gridTemplateColumns: `repeat(${places}, minmax(0, 1fr))` }}>
            {examples.map(({ src }, index) => (
              <img key={src} src={src} alt="" data-out={index + 0.5 < at ? '' : undefined} />
            ))}
            {at > 0 && (
              <span className="choice-out" style={{ right: `calc(100% - ${left.slice(5, -1)} + 29px)` }}>
                받지 않음
              </span>
            )}
            <span className="choice-in" style={{ left: `calc(${left.slice(5, -1)} + 21px)` }}>
              <Icon name="check" /> 받음
            </span>
            <i style={{ left }} />
            <div
              role="slider"
              tabIndex={0}
              className="choice-handle"
              style={{ left }}
              aria-label="받을 사진의 기준"
              aria-valuemin={0}
              aria-valuemax={1}
              aria-valuenow={preview === 'person' ? 1 : 0}
              aria-valuetext={PHOTO_CHOICES.find((c) => c.value === preview)!.label}
              onPointerDown={(event) => event.currentTarget.setPointerCapture(event.pointerId)}
              onPointerMove={(event) => event.currentTarget.hasPointerCapture(event.pointerId) && pull(event)}
              onPointerUp={() => {
                if (pulled !== undefined) choose(nearest(pulled));
                setPulled(undefined);
              }}
              onPointerCancel={() => setPulled(undefined)}
              onKeyDown={(event: KeyboardEvent) => {
                const next = { ArrowLeft: 'any_trace', ArrowDown: 'any_trace', ArrowRight: 'person', ArrowUp: 'person' }[event.key] as 'any_trace' | 'person' | undefined;
                if (!next) return;
                event.preventDefault();
                choose(next);
              }}
            >
              <Icon name="grip-vertical" />
            </div>
          </div>
          <div className="choice-scale sui-small sui-muted">
            <span>사람 없음</span>
            <i />
            <span>사람이 또렷함</span>
          </div>
        </>
      )}
      <div className="choice-more">
        <span className="sui-small sui-muted">애매한 사진을 어디까지 받을지 저장된 사진을 보며 정할 수 있습니다.</span>
        <Button icon="scan-search" onClick={onDraw}>
          기준 자세히 정하기
        </Button>
      </div>
    </Panel>
  );
}

function Enroll({ engine: { joining } }: { engine: EngineView }) {
  const [code, setCode] = useState('');
  const [computer, setComputer] = useState(joining?.computer ?? '');
  if (!joining) return null;
  return (
    <form
      className="enroll"
      onSubmit={(event) => {
        event.preventDefault();
        ask({ type: 'enroll', code: code.trim(), computer: computer.trim() });
      }}
    >
      <p className="sui-muted">서버 화면에서 만든 한 번 쓰는 코드를 넣으면 이 컴퓨터가 연결됩니다.</p>
      {joining.problem && !joining.busy && (
        <Notice tone="warn" title="연결하지 못했습니다">
          {joining.problem}
        </Notice>
      )}
      <TextField label="연결 코드" value={code} autoComplete="off" onChange={(e) => setCode(e.target.value)} />
      <TextField label="이 컴퓨터 이름" note="영문, 숫자, 빈칸, 점, 밑줄, 하이픈만 쓸 수 있습니다." value={computer} onChange={(e) => setComputer(e.target.value)} />
      <Button tone="primary" type="submit" disabled={joining.busy || !code.trim() || !/^[A-Za-z0-9][A-Za-z0-9._ -]{0,127}$/.test(computer.trim())}>
        {joining.busy ? '연결하는 중' : '연결'}
      </Button>
    </form>
  );
}
