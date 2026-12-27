import { useEffect, useState, useSyncExternalStore, type ReactNode } from 'react';
import {
  Avatar,
  Button,
  Empty,
  Icon,
  IconButton,
  Notice,
  PageHead,
  Panel,
  PhotoTiles,
  Picker,
  Pipeline,
  ProgressBar,
  ago,
  count,
  countdown,
  date,
  lasting,
  profileLabel,
  secondsPerPhoto,
  situation,
  until,
  type IconName,
  type PickerItem,
  type Stage,
} from '../../../../ui/src';
import { mainAction, workChoice } from '../shared/presentation';
import type { AppView, Choice, EngineView, Facts, PhotoStage, PhotoStep, PhotosView, Run, Step } from '../shared/view';
import { BrowserSlot } from './BrowserSlot';
import { ask, bridge } from './bridge';
import { OutlinedPhoto } from './OutlinedPhoto';

const EVERYONE = '켜 둔 프로필 모두';

const DOING: Record<Step, { words: string; stage?: PhotoStage }> = {
  prepare: { words: '시작할 준비를 하는 중' },
  find: { words: '포스트 목록을 훑어보는 중' },
  open: { words: '포스트를 열어 보는 중' },
  download: { words: '사진을 내려받는 중', stage: 'download' },
  compare: { words: '이미 있는 사진인지 확인하는 중', stage: 'compare' },
  person: { words: '사람이 있는지 확인하는 중', stage: 'person' },
  send: { words: 'NAS에 저장하는 중', stage: 'nas' },
  check: { words: 'NAS에 잘 저장됐는지 확인하는 중', stage: 'nas' },
  stop: { words: '하던 사진까지 마무리하고 멈추는 중' },
};

const RESULT: Record<PhotoStep, { words: string; icon: IconName }> = {
  downloading: { words: '사진을 내려받는 중', icon: 'save' },
  comparing: { words: '이미 있는 사진인지 확인하는 중', icon: 'copy-check' },
  person: { words: '사람이 있는지 확인하는 중', icon: 'scan-face' },
  sending: { words: 'NAS에 저장하는 중', icon: 'hard-drive' },
  sent: { words: 'NAS에 저장했습니다', icon: 'hard-drive' },
  kept: { words: '이미 있는 사진이라 다시 저장하지 않았습니다', icon: 'copy-check' },
  no_person: { words: '사람이 없어 저장하지 않았습니다', icon: 'scan-face' },
};

/** What a photo goes through, in this order. */
const WAY: readonly { stage: PhotoStage; label: string; short: string; icon: IconName }[] = [
  { stage: 'download', label: '내려받기', short: '받기', icon: 'save' },
  { stage: 'person', label: '사람 확인', short: '사람', icon: 'scan-face' },
  { stage: 'compare', label: '중복 확인', short: '중복', icon: 'copy-check' },
  { stage: 'nas', label: 'NAS에 저장', short: '저장', icon: 'hard-drive' },
  { stage: 'caption', label: '캡션 쓰기', short: '캡션', icon: 'sparkles' },
];
/** Where a photo is on that way: at a stage, behind it, or out of it. */
const REACHED: Record<PhotoStep, { at: number; as: 'now' | 'done' | 'out' }> = {
  downloading: { at: 0, as: 'now' },
  person: { at: 1, as: 'now' },
  no_person: { at: 1, as: 'out' },
  comparing: { at: 2, as: 'now' },
  kept: { at: 2, as: 'out' },
  sending: { at: 3, as: 'now' },
  sent: { at: 3, as: 'done' },
};

/** The present time, moving only while something on the screen counts. */
function useNow(counting: boolean) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!counting) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [counting]);
  return now;
}

/** A window with room to spare shows the way of the photos as large as it was drawn for. */
function useRoomy() {
  const [query] = useState(() => matchMedia('(min-width: 1360px) and (min-height: 900px)'));
  return useSyncExternalStore(
    (changed) => {
      query.addEventListener('change', changed);
      return () => query.removeEventListener('change', changed);
    },
    () => query.matches,
  );
}

/** Without a computer that writes captions the way ends at the NAS. */
const wayOf = (photos: PhotosView) => WAY.filter(({ stage }) => stage !== 'caption' || photos.uncaptioned !== undefined);

/** Photos of this collection are saved and still get their caption. */
const captionsLeft = (run: Run, photos: PhotosView) => (run.state === 'done' && photos.uncaptioned) || 0;

function title({ run, engine }: AppView, who: string) {
  if (engine.switching) return '하던 일을 옮겨 두는 중';
  if (run.situation === 'sign_in' || (engine.instagram === 'needed' && run.state !== 'needs_you')) return '인스타그램에 로그인해 주세요';
  switch (run.state) {
    case 'working':
      return `${who}에서 새 사진을 가져오는 중`;
    case 'waiting':
      return run.until === undefined ? `${who} 기다리는 중` : `${who} 잠시 쉬는 중`;
    case 'paused':
      return `${who} 일시정지`;
    case 'needs_you':
      return `${who} 확인이 필요합니다`;
    case 'done':
      return captionsLeft(run, engine.photos) > 0 ? `${who} 캡션을 쓰는 중` : who;
    default:
      return who;
  }
}

/** How far it is, in one sentence. */
function reached(run: Run) {
  if (run.postsTotal !== undefined) return `포스트 ${count(run.postsTotal)}개 중 ${count(run.postsDone)}개를 확인했습니다.`;
  return run.found ? `지금까지 포스트 ${count(run.found)}개를 찾았습니다.${run.state === 'working' ? ' 더 있는지 아래로 내려 보고 있습니다.' : ''}` : '';
}

const known = (choice?: Choice) =>
  [
    choice?.photos === undefined ? '' : choice.photos === 0 ? '아직 받은 사진이 없습니다' : `저장한 사진 ${count(choice.photos)}장`,
    choice?.lastCheck === undefined ? '' : `마지막 확인 ${ago(new Date(choice.lastCheck))}`,
  ]
    .filter(Boolean)
    .join(' · ');

/** What is worth knowing about a profile beside its name. */
function lately(choice: Choice): string {
  if (choice.stopped) return '멈춘 곳부터 이어서 받기';
  if (choice.last) return `${ago(new Date(choice.last.at))} ${count(choice.last.saved)}장 저장`;
  if (choice.lastCheck !== undefined) return `${ago(new Date(choice.lastCheck))} 확인`;
  return choice.photos ? `${count(choice.photos)}장 저장됨` : '처음 수집';
}

export function Collect({ view, go }: { view: AppView; go: (screen: 'settings' | 'profiles' | 'captions' | 'history') => void }) {
  const { run, engine } = view;
  const { photos, facts } = engine;
  const now = useNow(run.state === 'working' || run.until !== undefined);
  const pause = run.pause && run.pause.until > now ? run.pause : undefined;
  const busy = run.state === 'working' || run.state === 'waiting';
  const started = busy || run.state === 'paused' || run.state === 'needs_you';
  const choice = engine.choices.find((c) => c.name === engine.selected);
  // A run over all profiles is at one of them.
  const who = started && run.profile ? profileLabel(run.profile, run.folder) : choice?.name ? profileLabel(choice.name, choice.folder) : EVERYONE;
  const face = engine.choices.find((c) => c.name && c.name === (started && run.profile ? run.profile : engine.selected))?.face;
  const main = mainAction(view);
  const keys = bridge().platform === 'mac' ? '⌘ Return' : 'Ctrl+Enter';
  const nothing = engine.connection === 'needs_code' || (engine.choices.length < 2 && !started);
  const left = captionsLeft(run, photos);
  const signIn = engine.instagram === 'needed';
  const notices = noticesOf(view, go, started);
  const roomy = useRoomy() && notices.length === 0;
  // After the work it stays as it ended, until something else is chosen.
  const way = !nothing && !signIn && (started || (run.state === 'done' && Object.values(photos.counts).some((n) => n > 0)));

  const chosen = workChoice(view);

  const lead =
    run.state === 'working' ? (
      <span className="doing">
        {reached(run) && <span>{reached(run)}</span>}
        <b data-resting={pause ? '' : undefined}>
          {pause
            ? `${situation(pause.situation).tone === 'ok' ? '잠깐 쉬는 중' : '계정을 지키려고 쉬는 중'}, ${until(new Date(pause.until))}에 이어서 합니다 (${countdown((pause.until - now) / 1000)})`
            : DOING[run.step ?? 'prepare'].words}
        </b>
        {chosen && <span>{chosen}</span>}
        {!pause && run.next !== undefined && run.next - now >= 1000 && <span>다음 동작까지 {lasting((run.next - now) / 1000)}</span>}
      </span>
    ) : run.state === 'waiting' && run.until !== undefined ? (
      `${reached(run)} ${until(new Date(run.until))}에 자동으로 이어서 합니다.`
    ) : run.state === 'paused' ? (
      `${reached(run)} 계속을 누르면 멈춘 곳부터 이어서 받습니다. ${chosen ?? ''}`
    ) : run.state === 'done' ? (
      `${view.saved > 0 ? `새 사진 ${count(view.saved)}장을 모두 저장했습니다.` : '새로 올라온 사진이 없습니다.'}${left > 0 ? ` 캡션 ${count(left)}장이 남았습니다. 앱을 닫아도 계속 씁니다.` : ''}`
    ) : run.state === 'needs_you' ? (
      '받은 사진은 모두 그대로 있습니다.'
    ) : engine.unfinished ? (
      '받다가 멈춘 일이 있습니다. 계속을 누르면 멈춘 곳부터 이어서 받습니다.'
    ) : engine.selected ? (
      known(choice) || '아직 받지 않은 새 사진만 찾아서 저장합니다.'
    ) : (
      `프로필 ${count(engine.choices.length - 1)}개에서 새로 올라온 사진만 차례대로 받습니다.`
    );

  const writing = photos.now?.caption?.writing === true;
  const { counts } = photos;
  const reachedBy: Record<PhotoStage, number> = {
    download: counts.downloaded,
    person: counts.checked,
    compare: counts.compared,
    nas: counts.saved,
    caption: counts.captioned,
  };
  const stages: Stage[] = wayOf(photos).map(({ stage, label, icon }) => ({
    id: stage,
    label,
    icon,
    count: reachedBy[stage],
    ...(stage === 'caption' ? { left: photos.uncaptioned } : {}),
  }));

  return (
    <main className="collect" data-way={way ? (roomy ? 'tall' : 'low') : undefined}>
      <PageHead
        before={
          nothing ? undefined : who === EVERYONE ? (
            <span className="everyone" aria-hidden="true">
              <Icon name="users" />
            </span>
          ) : (
            <Avatar name={who} {...(face ? { src: face } : {})} size={68} />
          )
        }
        title={nothing ? '새 사진 받기' : title(view, who)}
        lead={nothing ? '켜 둔 프로필에서 새로 올라온 사진만 받아 NAS에 저장합니다.' : lead}
      >
        {(busy || (run.state === 'paused' && engine.unfinished)) && (
          <Button icon="square" disabled={run.step === 'stop' || engine.switching} title="멈추고 다른 프로필을 고릅니다. 나중에 이어서 받을 수 있습니다." onClick={() => ask({ type: 'stop' })}>
            중지
          </Button>
        )}
        {main && (
          <Button tone="primary" icon={main.icon} disabled={main.off} title={`${main.label} (${keys})`} onClick={() => ask(main.command)}>
            {main.label}
          </Button>
        )}
      </PageHead>

      {/* Never a bar that only moves: a rest runs out, posts fill up, and before that there is none. */}
      {way &&
        (pause ? (
          <ProgressBar label="쉬는 시간" value={Math.max(0, pause.until - now)} max={pause.until - pause.from} still />
        ) : left > 0 ? (
          <ProgressBar label="쓴 캡션" value={counts.captioned} max={counts.captioned + left} still={!writing} />
        ) : (
          <ProgressBar label="확인한 포스트" value={run.postsDone} max={run.postsTotal ?? 1} still={run.state !== 'working'} />
        ))}
      {notices}

      {way && (
        <div className="way">
          {facts && <FactsLine run={run} facts={facts} now={now} onSkipped={() => go('history')} />}
          <Pipeline
            size={roomy ? 'tall' : 'low'}
            running={(run.state === 'working' && !pause && run.step !== 'stop') || writing}
            active={run.state === 'working' && !pause ? DOING[run.step ?? 'prepare'].stage : undefined}
            ahead={run.state === 'working' ? Math.max(0, (run.postsTotal ?? run.found ?? 0) - run.postsDone) : 0}
            stages={stages}
            photos={photos.flow}
            drops={[
              { label: '사람 없는 사진', count: counts.noPerson, detail: '저장하지 않음', stage: 'person' },
              { label: '이미 있는 사진', count: counts.kept, detail: '다시 저장하지 않음', stage: 'compare' },
            ].filter((drop) => drop.count > 0)}
          />
        </div>
      )}

      {!nothing && (
        <div className="below" data-wide={signIn || !way ? '' : undefined}>
          {signIn || (way && engine.instagram === 'watch') ? (
            <Panel
              className="page"
              title={
                <>
                  <Icon name="lock" />
                  인스타그램 화면
                  <span>{signIn ? '여기서 직접 마쳐 주세요' : view.signedIn ? '내 계정으로 로그인됨' : who}</span>
                </>
              }
              action={
                !signIn && <PageDoing run={run} photos={photos} pause={!!pause} />
              }
            >
              {engine.pageOpen ? <BrowserSlot /> : <Opening run={run} engine={engine} who={who} />}
            </Panel>
          ) : (
            <Panel title="최근에 저장한 사진" className="latest">
              {photos.latest.length > 0 ? (
                <PhotoTiles label={`${who}의 최근 사진 ${photos.latest.length}장`} photos={photos.latest} />
              ) : (
                <Empty icon="images" title="아직 보여 줄 사진이 없습니다">
                  <p>새 사진을 받으면 저장되는 대로 여기에 보입니다.</p>
                </Empty>
              )}
            </Panel>
          )}
          {way && (pause && !writing ? <Rest from={pause.from} until={pause.until} now={now} /> : <NowPhoto view={view} />)}
          <Profiles view={view} busy={busy} onProfiles={() => go('profiles')} />
        </div>
      )}
    </main>
  );
}

/** What happens in the page above this line, from the same news as the way of the photos. */
function PageDoing({ run, photos, pause }: { run: Run; photos: PhotosView; pause: boolean }) {
  const fetching = run.step === 'download' && photos.now?.step === 'downloading' ? photos.now : undefined;
  const words =
    run.state !== 'working' || run.step === 'stop'
      ? undefined
      : pause
        ? '쉬는 중'
        : run.step === 'find'
          ? '포스트를 찾는 중'
          : fetching
            ? `${fetching.slide}번째 사진을 받는 중`
            : run.step === 'open' || run.step === 'download'
              ? '포스트를 여는 중'
              : run.step && '받은 사진을 확인하는 중';
  return (
    <span className="page-doing" title="보기만 할 수 있습니다. 수집을 방해하지 않도록 눌러도 움직이지 않게 막아 두었습니다." data-live={words && !pause ? '' : undefined}>
      {words ? <b key={words}>{words}</b> : '보기 전용'}
    </span>
  );
}

/** How far this one photo is. Each part fills when that has really happened. */
function PhotoWay({ now, photos }: { now: NonNullable<PhotosView['now']>; photos: PhotosView }) {
  const { at, as } = now.caption ? { at: 4, as: now.caption.writing ? ('now' as const) : ('done' as const) } : REACHED[now.step];
  return (
    <ol className="photo-way" aria-label="이 사진의 진행">
      {wayOf(photos).map(({ stage, label, short, icon }, index) => {
        const state = index < at ? 'done' : index === at ? as : undefined;
        return (
          <li key={stage} data-state={state} title={label} aria-current={state === 'now' ? 'step' : undefined}>
            <span>
              <Icon name={state === 'done' ? 'check' : state === 'out' ? 'x' : icon} />
            </span>
            <em>{short}</em>
          </li>
        );
      })}
    </ol>
  );
}

function noticesOf(view: AppView, go: (screen: 'settings' | 'profiles' | 'captions') => void, started: boolean): ReactNode[] {
  const { run, engine } = view;
  const why = run.situation && situation(run.situation, run.until === undefined ? undefined : new Date(run.until));
  const trouble = situation(engine.trouble ?? 'server_lost');
  const left = engine.photos.uncaptioned ?? 0;
  return [
    engine.connection === 'needs_code' && (
      <Notice
        key="code"
        tone="warn"
        icon="server"
        title="아직 서버에 연결하지 않았습니다"
        actions={
          <Button tone="primary" onClick={() => go('settings')}>
            연결하기
          </Button>
        }
      >
        연결하면 저장해 둔 프로필을 가져오고, 받은 사진을 NAS에 저장합니다.
      </Notice>
    ),
    engine.connection === 'connected' && engine.choices.length < 2 && !started && (
      <Notice
        key="empty"
        icon="users"
        title="받을 프로필이 아직 없습니다"
        actions={
          <Button tone="primary" icon="plus" onClick={() => go('profiles')}>
            프로필 추가
          </Button>
        }
      >
        프로필을 추가하고 켜 두면 바로 새 사진을 받을 수 있습니다.
      </Notice>
    ),
    ['problem', 'unread'].includes(engine.connection) && (
      <Notice
        key="server"
        tone="warn"
        icon="server"
        title={trouble.title}
        actions={<Button onClick={() => ask({ type: 'check-connection' })}>다시 확인</Button>}
      >
        {`${trouble.doing} ${trouble.youCan ?? ''}`}
      </Notice>
    ),
    engine.captions?.no_server && !['problem', 'unread'].includes(engine.connection) && run.state !== 'needs_you' && (
      <Notice
        key="captions-server"
        tone="warn"
        icon="server"
        title={situation('captions_no_server').title}
        actions={<Button onClick={() => go('captions')}>캡션 화면 열기</Button>}
      >
        {situation('captions_no_server').doing}
      </Notice>
    ),
    engine.captions?.stuck && !engine.captions.no_server && run.state !== 'needs_you' && left > 0 && (
      <Notice
        key="captions"
        tone="warn"
        icon="sparkles"
        title="캡션은 나중에 이어서 씁니다"
        actions={<Button onClick={() => go('captions')}>캡션 화면 열기</Button>}
      >
        {`지금은 캡션을 쓰는 컴퓨터에 닿지 않습니다. 사진은 그대로 받고, 컴퓨터가 돌아오면 남은 ${count(left)}장을 저절로 이어서 씁니다.`}
      </Notice>
    ),
    engine.forgetful && (
      <Notice key="forgetful" tone="warn" icon="hard-drive" title="진행 상황을 이 컴퓨터에 적어 두지 못했습니다">
        받은 사진은 안전합니다. 디스크 공간이 남아 있는지 확인해 주세요.
      </Notice>
    ),
    why && run.state !== 'paused' && !(['problem', 'unread'].includes(engine.connection) && run.situation === (engine.trouble ?? 'server_lost')) && (
      <Notice
        key="why"
        tone={why.tone}
        icon={['rest', 'pace', 'pace_day'].includes(run.situation ?? '') ? 'clock' : 'triangle-alert'}
        title={why.title}
        {...(run.state === 'waiting' && run.until !== undefined
          ? { actions: <Button onClick={() => ask({ type: 'cancel-wait' })}>자동으로 이어서 하지 않기</Button> }
          : {})}
      >
        {run.situation === 'sign_in'
          ? '아래 화면에서 로그인하면 저절로 이어서 받습니다. 받은 사진은 그대로 있습니다.'
          : run.situation === 'check_screen'
            ? `${why.doing} 아래 화면에서 마친 뒤 계속을 눌러 주세요.`
            : `${why.doing} ${why.youCan ?? ''}`}
      </Notice>
    ),
  ].filter((notice) => !!notice);
}

/** Before the page is there, its place says what is waited for and how far that is. */
function Opening({ run, engine, who }: { run: Run; engine: EngineView; who: string }) {
  const asked = run.state === 'working' || run.state === 'waiting';
  const claimed = run.found !== undefined;
  const steps = [
    { words: '서버와 연결했습니다', done: engine.connection === 'connected' },
    { words: claimed ? '서버에서 할 일을 받았습니다' : (run.state === 'waiting' && run.situation ? situation(run.situation).title : '서버에서 할 일을 받는 중'), done: claimed },
    { words: `인스타그램에서 ${who} 페이지를 여는 중`, done: false },
  ];
  const current = steps.findIndex((step) => !step.done);
  return (
    <ol className="opening" aria-label="시작하는 중">
      {steps.map((step, index) => (
        <li key={index} data-state={step.done ? 'done' : asked && index === current ? 'now' : undefined}>
          <span aria-hidden="true">{step.done ? <Icon name="check" /> : index + 1}</span>
          {step.words}
        </li>
      ))}
    </ol>
  );
}

function Profiles({ view, busy, onProfiles }: { view: AppView; busy: boolean; onProfiles: () => void }) {
  const { run, engine } = view;
  const everyone = engine.selected === '';
  const add = (
    <Button tone="quiet" icon="plus" onClick={onProfiles}>
      프로필 추가
    </Button>
  );
  if (busy) {
    // In the order of the run over all profiles, those before the present one are behind it.
    const names = engine.choices.filter((c) => c.name);
    const at = names.findIndex((c) => c.name === run.profile);
    const next = everyone && at >= 0 ? [...names.slice(at + 1), ...names.slice(0, at)] : names.filter((c) => c.name !== run.profile);
    return (
      <Panel title={everyone ? '다음 차례' : '다른 프로필'} className="next" action={add}>
        <ul aria-label={everyone ? '다음 차례' : '다른 프로필'}>
          {next.map((c) => (
            <li key={c.name}>
              <Avatar name={c.name} {...(c.face ? { src: c.face } : {})} size={44} />
              <div>
                <b title={profileLabel(c.name, c.folder)}>{profileLabel(c.name, c.folder)}</b>
                <span className="sui-small sui-muted">{lately(c)}</span>
              </div>
              <IconButton icon="ellipsis" label={`${c.name} 관리`} onClick={onProfiles} />
            </li>
          ))}
          {next.length === 0 && <li className="sui-muted">다른 프로필이 없습니다.</li>}
        </ul>
        {!everyone && next.length > 0 && <p className="sui-small sui-faint">중지하면 다른 프로필을 고를 수 있습니다.</p>}
      </Panel>
    );
  }
  const items: PickerItem[] = engine.choices.map((c) => ({
    id: c.name,
    label: c.name ? profileLabel(c.name, c.folder) : EVERYONE,
    group: !c.name,
    note: c.name ? lately(c) : c.stopped ? lately(c) : `${count(engine.choices.length - 1)}개`,
    avatar: c.face,
  }));
  return (
    <Panel title="받을 프로필" className="next" action={add}>
      <Picker
        label="프로필"
        items={items}
        value={engine.selected}
        locked={engine.switching ? '하던 일을 옮겨 두고 있습니다.' : undefined}
        onPick={(name) => ask(name ? { type: 'select-profile', name } : { type: 'all-profiles' })}
      />
    </Panel>
  );
}

type Fact = { label: string; value: string; tone?: 'warn' | 'bad'; first?: boolean; skipped?: boolean };

/** Silence for longer than this is told, unless a rest or a pause explains it. */
const SILENT = 60_000;

function factsOf(run: Run, facts: Facts, now: number): Fact[] {
  const working = run.state === 'working';
  const spent = (run.elapsed ?? 0) + (working && run.startedAt !== undefined ? now - run.startedAt : 0);
  const list: (Fact | false | undefined)[] = [
    spent > 0 && { label: '걸린 시간', value: countdown(spent / 1000), first: true },
    facts.left !== undefined && facts.left > 0 && { label: '남은 포스트', value: `${count(facts.left)}개${facts.more ? ' 이상' : ''}`, first: true },
    working && run.finish !== undefined && { label: '끝나는 시간', value: `${until(new Date(run.finish))}쯤`, first: true },
    working &&
      !run.pause &&
      (run.next ?? 0) < now &&
      facts.heard !== undefined &&
      now - facts.heard > SILENT && { label: '마지막 소식', value: ago(new Date(facts.heard)), tone: 'warn' },
    facts.failed > 0 && { label: '받지 못한 사진', value: `${count(facts.failed)}장`, tone: 'bad' },
    facts.before > 0 && { label: '전에 받은 포스트', value: `${count(facts.before)}개` },
    facts.later > 0 && { label: '나중에 다시 볼 포스트', value: `${count(facts.later)}개` },
    facts.skipped.count > 0 && { label: '건너뛴 포스트', value: `${count(facts.skipped.count)}개`, skipped: true },
    facts.unsure > 0 && { label: '사람인지 애매한 사진', value: `${count(facts.unsure)}장` },
  ];
  return list.filter((fact): fact is Fact => !!fact);
}

function FactsLine({ run, facts, now, onSkipped }: { run: Run; facts: Facts; now: number; onSkipped: () => void }) {
  return (
    <dl className="facts">
      {factsOf(run, facts, now).map(({ label, value, tone, first, skipped }) => (
        <div key={label} data-tone={tone} data-first={first ? '' : undefined}>
          <dt>{label}</dt>
          <dd>{skipped ? <button onClick={onSkipped}>{value}</button> : value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** A rest as a clock that runs down, so it is never taken for work that hangs. */
function Rest({ from, until: end, now }: { from: number; until: number; now: number }) {
  const left = Math.max(0, end - now);
  return (
    <Panel className="rest">
      <div className="rest-clock" role="timer">
        <svg viewBox="0 0 120 120" aria-hidden="true">
          <circle cx="60" cy="60" r="54" />
          <circle cx="60" cy="60" r="54" pathLength={100} strokeDasharray={`${(left / (end - from)) * 100} 100`} />
        </svg>
        <b>{countdown(left / 1000)}</b>
      </div>
      <div>
        <h2>쉬는 중</h2>
        <p>{until(new Date(end))}에 이어서 합니다.</p>
        <p className="sui-small sui-muted">계정을 지키려고 천천히 받고 있습니다. 그대로 두면 됩니다.</p>
      </div>
    </Panel>
  );
}

function NowPhoto({ view: { run, engine } }: { view: AppView }) {
  const { now } = engine.photos;
  const words = now?.caption;
  const heading = run.state === 'working' || words?.writing ? '지금 보는 사진' : '마지막으로 본 사진';
  if (!now)
    return (
      <Panel className="now">
        <div className="now-frame">
          <Icon name="images" />
        </div>
        <div className="now-words">
          <h2>{heading}</h2>
          <p className="sui-small sui-muted">{run.state === 'working' ? '새 사진을 찾으면 여기에 보입니다.' : '아직 새 사진이 없습니다.'}</p>
        </div>
      </Panel>
    );
  const step = RESULT[now.step];
  const left = now.step === 'kept' || now.step === 'no_person';
  return (
    <Panel className="now">
      <div className="now-frame" data-step={now.caption ? 'caption' : now.step} data-left={left ? '' : undefined}>
        {now.src ? <OutlinedPhoto key={now.id} src={now.src} {...(now.outline ? { outline: now.outline } : {})} {...(now.person === undefined ? {} : { person: now.person })} /> : <Icon name="save" />}
        {now.src && now.step === 'person' && now.person === undefined && run.state === 'working' && <i className="now-scan" />}
        {left && <strong key={now.step}>{now.step === 'kept' ? '이미 있음' : '사람 없음'}</strong>}
      </div>
      <div className="now-words">
        <h2>{heading}</h2>
        <p className="sui-small sui-muted">
          {now.posted === undefined ? '포스트의' : `${date(new Date(now.posted))} 포스트,`} {now.slide}번째 사진
        </p>
        <PhotoWay now={now} photos={engine.photos} />
        <p className="now-caption" data-writing={words?.writing ? '' : undefined} key={words ? 'caption' : now.step}>
          {words ? words.text : step.words}
          {words?.writing && <i aria-hidden="true" />}
        </p>
        {words ? (
          <div className="now-who sui-small sui-muted">
            <span>
              <Icon name="cpu" /> {words.computer}
              {words.writing ? '에서 캡션 쓰는 중' : '에서 캡션을 썼습니다'}
            </span>
            {words.seconds !== undefined && (
              <span>
                <Icon name="clock" /> {secondsPerPhoto(words.seconds)}
              </span>
            )}
          </div>
        ) : (
          <div className="now-who sui-small sui-muted">
            <span>
              <Icon name={step.icon} /> {now.step === 'sent' && engine.photos.uncaptioned !== undefined ? '캡션 차례를 기다립니다' : '한 장씩 차례로 확인합니다'}
            </span>
          </div>
        )}
      </div>
    </Panel>
  );
}
