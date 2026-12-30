// Screens made only of the shared parts, with invented data, to look at and to test.
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  AppBar,
  Avatar,
  Button,
  ChoiceCards,
  Dialog,
  Empty,
  IconButton,
  Notice,
  Page,
  PageHead,
  ProblemNotice,
  Panel,
  Pipeline,
  ProfileList,
  ProfileRow,
  ProgressBar,
  Segmented,
  SettingRow,
  Skeleton,
  SpeedList,
  Stat,
  Status,
  Switch,
  Tag,
  TextField,
  applyTheme,
  count,
  situation,
  type Computer,
  type Theme,
} from '../src';
import { LANGUAGES, speak } from '../src/words/language';
import { logo, person, thing } from './art';
import './styles.css';

const told = LANGUAGES.find((one) => one === document.documentElement.lang);
if (told) speak(told);
const query = new URLSearchParams(location.search);
const theme = (query.get('t') ?? 'system') as Theme;
applyTheme(theme);
const NOW = new Date(2026, 11, 27, 1, 30);

type Screen = 'collect' | 'profiles' | 'progress' | 'captions' | 'settings';
const SERVER: Screen[] = ['profiles', 'progress'];

const PEOPLE = [
  { name: 'demo_haru', total: 12482, on: true },
  { name: 'demo_minseo', total: 8310, on: true },
  { name: 'demo_jiwoo', total: 21077, on: true },
  { name: 'demo_eunji', total: 3204, on: true },
  { name: 'demo_sora', total: 0, on: true },
  { name: 'demo_nari', total: 14650, on: false },
];

function Collect() {
  const [running, setRunning] = useState(true);
  const [step, setStep] = useState(0);
  const order = ['save', 'person', 'same', 'caption', 'nas'];
  const at = (n: number) => order[(n + step) % order.length] ?? 'save';
  return (
    <Page>
      <PageHead
        before={<Avatar name="demo_haru" src={person(0)} size={68} />}
        title="demo_haru에서 새 사진을 가져오는 중"
        lead="새 포스트 212개 중 148개를 확인했습니다. 지난번에 멈춘 곳부터 이어서 받고 있습니다."
      >
        <Button icon="square">중지</Button>
        <Button
          tone="primary"
          icon={running ? 'pause' : 'play'}
          onClick={() => setRunning(!running)}
        >
          {running ? '일시정지' : '계속'}
        </Button>
      </PageHead>
      <ProgressBar label="확인한 포스트" value={148} max={212} still={!running} />
      <Pipeline
        ahead={2}
        running={running}
        stages={[
          { id: 'save', label: '내려받기', icon: 'save', count: 486 },
          { id: 'person', label: '사람 확인', icon: 'scan-face', count: 481 },
          { id: 'same', label: '중복 확인', icon: 'copy-check', count: 408 },
          { id: 'caption', label: '캡션 쓰기', icon: 'sparkles', count: 352 },
          { id: 'nas', label: '저장', icon: 'hard-drive', count: 349 },
        ]}
        photos={[
          ...[0, 1, 2, 3, 4].map((n) => ({ id: `p${n}`, src: person(n + 2), stage: at(n) })),
          { id: 'none', src: thing(), stage: 'person', dropped: true },
          { id: 'dup', src: person(9), stage: 'same', dropped: true },
          { id: 'b', src: person(11), stage: 'nas', passed: true },
          { id: 'c', src: person(12), stage: 'nas', passed: true },
        ]}
        drops={[
          { label: '사람 없는 사진', count: 71, detail: '저장하지 않음', stage: 'person', why: '사람 없음' },
          { label: '이미 있는 사진', count: 38, detail: '다시 저장하지 않음', stage: 'same', why: '이미 있음', known: true },
        ]}
      />
      <Button tone="quiet" icon="arrow-right" id="step" onClick={() => setStep(step + 1)}>
        다음 장면
      </Button>
      <div className="sui-columns">
        <Panel title="지금 보는 사진">
          <p className="sui-small sui-muted">2026년 12월 24일 포스트, 3번째 사진</p>
          <p>woman with chestnut bob haircut, wearing a yellow summer dress</p>
          <p className="sui-small sui-muted">이 Mac에서 캡션 쓰는 중 · 한 장에 2.8초</p>
        </Panel>
        <Panel title="다음 차례" action={<Button tone="quiet" icon="plus">프로필 추가</Button>}>
          {PEOPLE.slice(1, 4).map((p, i) => (
            <SettingRow key={p.name} title={p.name} note="새 포스트 확인 전">
              <IconButton icon="ellipsis" label={`${p.name} 더 보기`} data-n={i} />
            </SettingRow>
          ))}
        </Panel>
      </div>
    </Page>
  );
}

function Profiles() {
  const [people, setPeople] = useState(PEOPLE);
  const [search, setSearch] = useState('');
  const [open, setOpen] = useState<string>();
  const [rank, setRank] = useState<'first' | 'normal' | 'later'>('normal');
  const found = people.filter((p) => p.name.includes(search));
  return (
    <Page>
      <PageHead title={`프로필 ${count(people.length)}개`}>
        <TextField
          raised
          hideLabel
          label="프로필 찾기"
          icon="search"
          placeholder="이름, 폴더로 찾기"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <Button tone="primary" icon="plus" onClick={() => setOpen('')}>
          프로필 추가
        </Button>
      </PageHead>
      {found.length === 0 ? (
        <Empty icon="search" title="찾는 프로필이 없습니다">
          <p>이름이나 폴더의 일부만 입력해도 됩니다.</p>
        </Empty>
      ) : (
        <ProfileList label="프로필">
          {found.map((p) => {
            const i = PEOPLE.findIndex((other) => other.name === p.name);
            return (
              <ProfileRow
                key={p.name}
                name={p.name}
                detail={`${count(p.total)}장`}
                avatar={person(i)}
                {...(p.total && query.get('photos') !== 'no'
                  ? { photos: [1, 2, 3, 4, 5].map((n) => person(i * 7 + n)) }
                  : {})}
                enabled={p.on}
                selected={i === 0}
                onEnabled={(on) =>
                  setPeople(people.map((o) => (o.name === p.name ? { ...o, on } : o)))
                }
                onOpen={() => setOpen(p.name)}
                state={
                  i === 0 ? (
                    <>
                      <b>새 사진 349장</b>
                      <div className="sui-small sui-muted">이 Mac이 수집 중</div>
                      <ProgressBar label={`${p.name} 진행`} value={70} />
                    </>
                  ) : i === 1 ? (
                    <Tag tone="select">다음 차례</Tag>
                  ) : i === 3 ? (
                    <Tag tone="warn">요청 제한, 07:20에 재개</Tag>
                  ) : p.on ? (
                    <span className="sui-small sui-muted">{p.total ? '어제' : '아직 수집 전'}</span>
                  ) : (
                    <span className="sui-small sui-faint">꺼짐</span>
                  )
                }
              />
            );
          })}
        </ProfileList>
      )}
      <Dialog
        sheet
        open={open !== undefined}
        title={open || '프로필 추가'}
        onClose={() => query.has('keep') || setOpen(undefined)}
        footer={
          <>
            {open && <Button tone="danger">프로필 삭제</Button>}
            <Button tone="primary" onClick={() => setOpen(undefined)}>
              저장
            </Button>
          </>
        }
      >
        <TextField key={open} label="인스타그램 이름" defaultValue={open} />
        <TextField label="NAS 폴더" icon="folder" note="다음 수집부터 적용됩니다." />
        <Segmented
          label="수집 순서"
          value={rank}
          onChange={setRank}
          options={[
            { value: 'first', label: '먼저' },
            { value: 'normal', label: '보통' },
            { value: 'later', label: '나중에' },
          ]}
        />
      </Dialog>
    </Page>
  );
}

function Progress() {
  const wait = situation('too_many_requests', new Date(2026, 11, 27, 7, 20), NOW);
  const nas = situation('storage_away');
  return (
    <Page>
      <PageHead title="진행 상황" lead="컴퓨터 3대 중 1대가 수집하고 있습니다." />
      <Notice
        tone={wait.tone}
        icon="clock"
        title={wait.title}
        actions={<Button>자동 재개 취소</Button>}
      >
        {wait.doing}
      </Notice>
      <ProblemNotice words={nas} />
      <Panel title="오늘">
        <div className="sui-stats">
          <Stat value={count(349)} label="저장한 사진" />
          <Stat value={count(71)} label="사람 없는 사진" />
          <Stat value={count(38)} label="이미 있던 사진" />
          <Stat value="0" label="문제" />
        </div>
      </Panel>
      <div className="sui-columns">
        <Panel title="거실 Mac" action={<Status>수집 중</Status>}>
          <p>demo_haru · 148 / 212 포스트</p>
          <ProgressBar label="거실 Mac 진행" value={148} max={212} />
        </Panel>
        <Panel title="작업 PC" action={<Status tone="warn">기다림</Status>}>
          <p>demo_eunji · 07:20에 이어서</p>
          <ProgressBar label="작업 PC 진행" value={12} max={40} still />
        </Panel>
        <Panel title="노트북" action={<Status tone="off">쉼</Status>}>
          <p className="sui-muted">할 일이 없습니다</p>
        </Panel>
      </div>
      <Skeleton />
    </Page>
  );
}

const COMPUTERS: Computer[] = [
  { id: 'mac', name: '이 Mac', detail: 'M4', icon: 'laptop', seconds: 2.8, state: 'using', photo: person(0) },
  { id: 'pc', name: 'Windows PC', detail: 'RTX 4070', icon: 'monitor', seconds: 1.6, state: 'ready' },
  { id: 'srv', name: '서버', detail: 'RTX 4000', icon: 'server', state: 'away' },
];

function Captions() {
  const [mode, setMode] = useState<'auto' | 'here' | 'pick'>('auto');
  const [order, setOrder] = useState(COMPUTERS.map((c) => c.id));
  const [limit, setLimit] = useState(6);
  return (
    <Page>
      <PageHead title="캡션은 어떤 컴퓨터가 쓸까요?" lead="컴퓨터 3대를 찾았습니다.">
        <Button icon="plus">컴퓨터 추가</Button>
      </PageHead>
      <ChoiceCards
        label="캡션 컴퓨터 고르는 방법"
        value={mode}
        onChange={setMode}
        options={[
          {
            value: 'auto',
            icon: 'wand-sparkles',
            title: '알아서 고르기',
            text: '이 Mac을 먼저 쓰고, 느리면 다른 컴퓨터로 넘깁니다',
            recommended: true,
          },
          {
            value: 'here',
            icon: 'laptop',
            title: '이 Mac만 쓰기',
            text: '느려도 다른 컴퓨터로 사진을 보내지 않습니다',
          },
          { value: 'pick', icon: 'hand', title: '내가 고르기', text: '정해 둔 컴퓨터만 씁니다' },
        ]}
      />
      <Panel className="speeds">
        <SpeedList
          computers={order.flatMap((id) => COMPUTERS.filter((c) => c.id === id))}
          limit={limit}
          onLimit={setLimit}
          onOrder={setOrder}
        />
      </Panel>
    </Page>
  );
}

function Settings() {
  const [look, setLook] = useState<Theme>(theme);
  const [resume, setResume] = useState(true);
  const [notify, setNotify] = useState(true);
  return (
    <Page>
      <PageHead title="설정" lead="보통은 바꿀 필요가 없습니다." />
      <div className="sui-columns">
        <Panel title="앱 동작">
          <SettingRow title="Mac을 켜면 자동으로 이어서 수집">
            <Switch label="자동으로 이어서 수집" checked={resume} onChange={setResume} />
          </SettingRow>
          <SettingRow title="수집이 끝나면 알림 받기">
            <Switch label="끝나면 알림" checked={notify} onChange={setNotify} />
          </SettingRow>
          <SettingRow title="화면 모양">
            <Segmented
              label="화면 모양"
              value={look}
              onChange={(next) => {
                setLook(next);
                applyTheme(next);
              }}
              options={[
                { value: 'system', label: '기기처럼' },
                { value: 'light', label: '밝게' },
                { value: 'dark', label: '어둡게' },
              ]}
            />
          </SettingRow>
        </Panel>
        <Panel title="연결">
          <SettingRow title="서버">
            <Status>연결됨</Status>
          </SettingRow>
          <SettingRow title="인스타그램">
            <Status tone="bad">로그아웃됨</Status>
          </SettingRow>
          <SettingRow title="NAS">
            <Status tone="warn">확인 중</Status>
          </SettingRow>
        </Panel>
      </div>
    </Page>
  );
}

function App() {
  const [screen, setScreen] = useState((query.get('s') ?? 'collect') as Screen);
  const server = SERVER.includes(screen);
  const Body = {
    collect: Collect,
    profiles: Profiles,
    progress: Progress,
    captions: Captions,
    settings: Settings,
  }[screen];
  return (
    <>
      <AppBar<Screen>
        logo={logo}
        under={<span>{server ? '서버' : '0.00.00'}</span>}
        {...(server ? {} : { window: 'mac' as const })}
        current={screen}
        onSelect={setScreen}
        items={
          server
            ? [
                { id: 'profiles', label: '프로필', icon: 'users' },
                { id: 'progress', label: '진행 상황', icon: 'activity', waiting: 1 },
              ]
            : [
                { id: 'collect', label: '수집', icon: 'images' },
                { id: 'captions', label: '캡션', icon: 'sparkles' },
                { id: 'settings', label: '설정', icon: 'settings-2' },
              ]
        }
      >
        <Status>{server ? 'NAS와 DB 일치' : '서버와 연결됨'}</Status>
      </AppBar>
      <Body />
    </>
  );
}

createRoot(document.getElementById('root')!).render(<App />);
