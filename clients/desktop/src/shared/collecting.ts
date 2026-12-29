// What the collect screen says for a view: words, numbers and marks, and no elements. How it is
// drawn is up to the renderer, so its looks may change without touching what it tells.
import { ago, count, countdown, date, lasting, profileLabel, until } from '../../../../ui/src/format';
import type { IconName } from '../../../../ui/src/icon-paths';
import { reason, situation, type Situation } from '../../../../ui/src/words';
import { beginNote, byStanding, dayNote, elsewhereNote, goesOn, goesOnAt, listsNote, mainAction, refusalNote, workChoice } from './presentation';
import type { AppView, Choice, Command, EngineView, Facts, Missed, Pause, PhotoStage, PhotoStep, PhotosView, Run, Step } from './view';

export const EVERYONE = '켜 둔 프로필 모두';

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

/** What happens, or happened, to one photo. */
export const RESULT: Record<PhotoStep, { words: string; icon: IconName }> = {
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
type Reached = 'now' | 'done' | 'out';
const REACHED: Record<PhotoStep, { at: number; as: Reached }> = {
  downloading: { at: 0, as: 'now' },
  person: { at: 1, as: 'now' },
  no_person: { at: 1, as: 'out' },
  comparing: { at: 2, as: 'now' },
  kept: { at: 2, as: 'out' },
  sending: { at: 3, as: 'now' },
  sent: { at: 3, as: 'done' },
};

/** Without a computer that writes captions the way ends at the NAS. */
const wayOf = (photos: PhotosView) => WAY.filter(({ stage }) => stage !== 'caption' || photos.uncaptioned !== undefined);

/** How far this one photo is. Each part fills when that has really happened. */
export function photoWay(now: NonNullable<PhotosView['now']>, photos: PhotosView) {
  const { at, as }: { at: number; as: Reached } = now.caption ? { at: 4, as: now.caption.writing ? 'now' : 'done' } : REACHED[now.step];
  return wayOf(photos).map((stage, index) => ({ ...stage, state: index < at ? ('done' as const) : index === at ? as : undefined }));
}

/** Photos of this collection are saved and still get their caption. */
const captionsLeft = (run: Run, photos: PhotosView) => (run.state === 'done' && photos.uncaptioned) || 0;

function title({ run, engine }: AppView, who: string) {
  if (engine.switching) return '하던 일을 옮겨 두는 중';
  if (engine.byHand === 'open') return '인스타그램 화면을 직접 쓰는 중';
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

/** What Instagram answered, while that is why the work rests. */
function refused({ refusal, situation, pause }: Run, now: number) {
  if (refusal) return refusalNote(refusal, now);
  return (pause?.situation ?? situation) === 'too_many_requests' ? '인스타그램에서 받은 오류의 기록이 이 컴퓨터에는 없습니다.' : '';
}

/** One line of what goes on: `now` is the main one, `resting` the same during a rest, and `refused` is small. */
export type Line = { as: 'text' | 'now' | 'resting' | 'refused'; words: string };
const lines = (...all: [Line['as'], string | false | undefined][]): Line[] => all.flatMap(([as, words]) => (words ? [{ as, words }] : []));

const MISSED: Partial<Record<Situation, string>> = {
  profile_private: '비공개',
  profile_gone: '인스타그램에 없음',
  profile_off: '꺼 둠',
  problem: '멈춘 일을 이어 갈 수 없음',
  server_disagrees: '서버의 기록과 맞지 않음',
  profile_replaced: '다른 사람일 수 있음',
  list_unread: '목록을 읽지 못함',
  posts_unread: '포스트를 읽지 못함',
  other_computer: '다른 컴퓨터가 받는 중이었음',
};
/** So many are named. The others are in the history. */
const NAMED = 5;
/** After a collection of all: the ones that it could not collect from. */
function missedNote(missed: readonly Missed[]) {
  const names = missed.slice(0, NAMED).map((one) => `${one.name}(${MISSED[one.situation] ?? situation(one.situation).title})`);
  return ` 받지 못한 프로필이 ${count(missed.length)}개 있습니다: ${names.join(', ')}${missed.length > NAMED ? ' 등' : ''}. 나머지는 모두 확인했습니다.`;
}

/** Where the present profile stands among all of them. */
const turnNote = (left: number) => (left > 0 ? `모두 받는 중입니다. 받다가 멈춘 프로필 ${count(left)}개를 이어서 받은 뒤 나머지를 받습니다.` : '모두 받는 중입니다. 이 프로필 다음에 나머지를 받습니다.');

/** The profiles that were chosen together, while it is about them. */
function chosenNote({ run, engine: { chosen, choices } }: AppView) {
  if (!chosen) return undefined;
  const { at, all, over } = chosen;
  if (over) return run.state === 'done' ? `고른 프로필 ${count(all)}개의 차례가 모두 끝났습니다. ` : undefined;
  if (run.state === 'working') return at < all ? `고른 프로필 ${count(all)}개 중 ${count(at)}번째입니다. 끝나면 다음 프로필을 받습니다.` : `고른 프로필 ${count(all)}개 중 마지막입니다.`;
  return choices.length ? `고른 프로필 ${count(all)}개 중 ${count(all - at + 1)}개가 남아 있습니다. ` : undefined;
}

/** What stands under the title: one sentence, or lines while something goes on or stands still. */
function lead(view: AppView, now: number, pause: Pause | undefined, choice: Choice | undefined): string | Line[] {
  const { run, engine } = view;
  const chosen = workChoice(view);
  const far = reached(run);
  const { length: stopped } = byStanding(engine.choices).stopped;
  if (engine.byHand === 'open' && run.elsewhere && !run.elsewhere.opens) return elsewhereNote(run.elsewhere);
  if (engine.byHand === 'open') return `앱은 지금 이 화면을 건드리지 않습니다. 마치면 다 했습니다를 눌러 주세요.${engine.afterHand ? ' 하던 일을 이어서 합니다.' : ''} 10분 동안 쓰지 않으면 저절로 돌려받습니다.`;
  if (run.state === 'working')
    return lines(
      ['text', chosenNote(view)],
      ['text', engine.inTurn !== undefined && turnNote(engine.inTurn)],
      ['text', far],
      pause ? ['resting', goesOn(pause.situation, pause.until, now)] : ['now', run.restsUntil !== undefined && run.restsUntil > now && run.step !== 'stop' ? '쉬는 시간이 얼마나 남았는지 확인하는 중' : DOING[run.step ?? 'prepare'].words],
      ['refused', pause && refused(run, now)],
      ['text', chosen],
      ['text', !pause && run.next !== undefined && run.next - now >= 1000 && `다음 동작까지 ${lasting((run.next - now) / 1000)}`],
    );
  if (run.state === 'waiting' && run.until !== undefined)
    // The clock below it says the rest.
    return far;
  if (run.state === 'paused') {
    const rests = run.restsUntil !== undefined && run.restsUntil > now ? `${until(new Date(run.restsUntil), new Date(now))}까지 쉰 뒤 ` : '';
    return `${chosenNote(view) ?? ''}${far} 계속을 누르면 ${rests}멈춘 곳부터 이어서 받습니다. ${chosen ?? ''}`;
  }
  if (run.state === 'done') {
    const left = captionsLeft(run, engine.photos);
    return `${chosenNote(view) ?? ''}${view.saved > 0 ? `새 사진 ${count(view.saved)}장을 모두 저장했습니다.` : '새로 올라온 사진이 없습니다.'}${left > 0 ? ` 캡션 ${count(left)}장이 남았습니다. 앱을 닫아도 계속 씁니다.` : ''}${engine.missed ? missedNote(engine.missed) : ''}`;
  }
  if (run.state === 'needs_you') return lines(['text', '받은 사진은 모두 그대로 있습니다.'], ['refused', refused(run, now)]);
  if (run.state === 'waiting') return `${far} ${run.triesAt !== undefined && run.triesAt > now ? `${until(new Date(run.triesAt), new Date(now))}에 저절로 다시 해 봅니다.` : '다시 할 수 있게 되면 저절로 이어서 합니다.'}`;
  if (engine.unfinished) return '받다가 멈춘 일이 있습니다. 계속을 누르면 멈춘 곳부터 이어서 받습니다.';
  if (engine.selected) return known(choice) || '아직 받지 않은 새 사진만 찾아서 저장합니다.';
  return `프로필 ${count(engine.choices.length - 1)}개에서 새로 올라온 사진만 차례대로 받습니다.${stopped > 0 ? ` 받다가 멈춘 ${count(stopped)}개부터 이어서 받습니다.` : ''}`;
}

/** The bar below the title. Never one that only moves: a rest runs out, posts fill up, and before that there is none. */
function bar({ run, engine: { photos } }: AppView, now: number, pause: Pause | undefined) {
  const left = captionsLeft(run, photos);
  if (pause) return { label: '쉬는 시간', value: Math.max(0, pause.until - now), max: pause.until - pause.from, still: true };
  if (left > 0) return { label: '쓴 캡션', value: photos.counts.captioned, max: photos.counts.captioned + left, still: !photos.now?.caption?.writing };
  return { label: '확인한 포스트', value: run.postsDone, max: run.postsTotal ?? 1, still: run.state !== 'working' };
}

/** The way of the photos: its stages with their numbers, and what fell out of it. */
function ribbon({ run, engine: { photos } }: AppView, pause: Pause | undefined) {
  const { counts } = photos;
  const writing = photos.now?.caption?.writing === true;
  const through: Record<PhotoStage, number> = { download: counts.downloaded, person: counts.checked, compare: counts.compared, nas: counts.saved, caption: counts.captioned };
  return {
    running: (run.state === 'working' && !pause && run.step !== 'stop') || writing,
    active: run.state === 'working' && !pause ? DOING[run.step ?? 'prepare'].stage : undefined,
    ahead: run.state === 'working' ? Math.max(0, (run.postsTotal ?? run.found ?? 0) - run.postsDone) : 0,
    stages: wayOf(photos).map(({ stage, label, icon }) => ({ id: stage, label, icon, count: through[stage], ...(stage === 'caption' ? { left: photos.uncaptioned } : {}) })),
    drops: [
      { label: '사람 없는 사진', count: counts.noPerson, detail: '저장하지 않음', stage: 'person', why: '사람 없음' },
      { label: '이미 있는 사진', count: counts.kept, detail: '다시 저장하지 않음', stage: 'compare', why: '이미 있음', known: true },
    ].filter((drop) => drop.count > 0),
  };
}

export type ScreenFact = { label: string; value: string; tone?: 'warn' | 'bad'; first?: boolean; skipped?: boolean };
/** Silence for longer than this is told, unless a rest or a pause explains it. */
const SILENT = 60_000;

function factsOf(run: Run, facts: Facts, now: number): ScreenFact[] {
  const working = run.state === 'working';
  const spent = (run.elapsed ?? 0) + (working && run.startedAt !== undefined ? now - run.startedAt : 0);
  const list: (ScreenFact | false | undefined)[] = [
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
  return list.filter((fact): fact is ScreenFact => !!fact);
}

/** What the screen says instead of the work: why it stands still, or what does not go on beside it. */
export type ScreenNotice = {
  key: string;
  tone: 'ok' | 'warn' | 'bad';
  icon: IconName;
  title: string;
  words: string;
  action?: { label: string; does: Command | 'captions' | 'profiles' | 'settings' };
};
/** The owner may look at Instagram for the cause, which the app cannot tell or not settle. */
const LOOK: readonly Run['situation'][] = ['other_login', 'restricted', 'profile_replaced', 'profile_private', 'profile_gone', 'page_changed', 'list_unread', 'posts_unread', 'gave_up', 'rate_limit_stopped', 'problem'];
export const BY_HAND = { label: '인스타그램 화면 직접 열기', does: { type: 'open-instagram' } } as const;
/** Where the owner finds what they have to change. */
const WHERE: Partial<Record<NonNullable<Run['situation']>, NonNullable<ScreenNotice['action']>>> = {
  no_folder: { label: '프로필 관리 열기', does: 'profiles' },
  no_profiles: { label: '프로필 관리 열기', does: 'profiles' },
  profile_off: { label: '프로필 관리 열기', does: 'profiles' },
  server_moved: { label: '설정 열기', does: 'settings' },
  connection_refused: { label: '설정 열기', does: 'settings' },
  update_required: { label: '설정 열기', does: 'settings' },
};
const TO_CAPTIONS = { label: '캡션 화면 열기', does: 'captions' } as const;

function notices(view: AppView, now: number): ScreenNotice[] {
  const { run, engine, mismatch } = view;
  const why = run.situation && situation(run.situation, run.until === undefined ? undefined : new Date(run.until));
  const trouble = situation(engine.trouble ?? 'server_lost');
  const away = engine.connection === 'problem' || engine.connection === 'unread';
  const { doing, title: unserved } = situation(engine.captions?.no_server || 'captions_no_server');
  const left = engine.photos.uncaptioned ?? 0;
  // Told before the work is refused. What only the settings lack is told there.
  const apart = mismatch && mismatch !== 'server_behind' && run.situation !== mismatch ? situation(mismatch) : undefined;
  const list: (ScreenNotice | false | undefined | '')[] = [
    away && {
      key: 'server',
      tone: 'warn',
      icon: 'server',
      title: trouble.title,
      words: `${trouble.doing} ${trouble.youCan ?? ''}`,
      action: { label: '다시 확인', does: { type: 'check-connection' } },
    },
    apart && { key: 'versions', tone: apart.tone, icon: 'triangle-alert', title: apart.title, words: `${apart.doing} ${apart.youCan ?? ''}` },
    engine.captions?.no_server && !away && run.state !== 'needs_you' && { key: 'captions-server', tone: 'warn', icon: 'server', title: unserved, words: doing, action: TO_CAPTIONS },
    // Told where a profile is chosen, before the work is begun.
    run.begins && !away && !engine.switching && { key: 'begins', tone: 'ok', icon: 'clock', title: '지금 시작해도 사진은 바로 받지 않습니다', words: beginNote(run, now) },
    engine.captions?.stuck &&
      !engine.captions.no_server &&
      run.state !== 'needs_you' &&
      left > 0 && {
        key: 'captions',
        tone: 'warn',
        icon: 'sparkles',
        title: '캡션은 나중에 이어서 씁니다',
        words: `지금은 캡션을 쓰는 컴퓨터에 닿지 않습니다. 사진은 그대로 받고, 컴퓨터가 돌아오면 남은 ${count(left)}장을 저절로 이어서 씁니다.`,
        action: TO_CAPTIONS,
      },
    engine.forgetful && {
      key: 'forgetful',
      tone: 'warn',
      icon: 'hard-drive',
      title: '진행 상황을 이 컴퓨터에 적어 두지 못했습니다',
      words: '받은 사진은 안전합니다. 디스크 공간이 남아 있는지 확인해 주세요.',
    },
    why &&
      run.state !== 'paused' &&
      !resting(run) &&
      // The line under the title says it already, and nothing can be finished in this page.
      !(engine.byHand === 'open' && run.elsewhere && !run.elsewhere.opens) &&
      !(away && run.situation === (engine.trouble ?? 'server_lost')) && {
        key: 'why',
        tone: why.tone,
        icon: 'triangle-alert',
        title: why.title,
        words:
          run.elsewhere && !engine.byHand
            ? elsewhereNote(run.elsewhere)
            : run.situation === 'sign_in'
            ? `아래 화면에서 로그인하면 저절로 이어서 받습니다. 로그인한 뒤에도 그대로면 위의 ‘${mainAction(view)?.label ?? '계속'}’ 버튼을 눌러 주세요.`
            : run.situation === 'check_screen'
              ? `${why.doing} 아래 화면에서 마치면 저절로 이어서 받습니다. 그대로면 계속을, 화면이 넘어가지 않으면 직접 열기를 눌러 주세요.`
              : `${why.doing} ${why.youCan ?? ''}`,
        ...(run.state === 'needs_you' && (LOOK.includes(run.situation) || run.elsewhere?.opens) && !engine.byHand ? { action: BY_HAND } : {}),
        ...(run.state === 'needs_you' && run.situation && WHERE[run.situation] ? { action: WHERE[run.situation]! } : {}),
      },
  ];
  return list.filter((notice): notice is ScreenNotice => !!notice);
}

type Resting = Run & { until: number };
const resting = (run: Run): run is Resting => run.state === 'waiting' && run.until !== undefined;
export type ScreenRest = { clock: string; at: string; then?: string; refused?: string; title: string; words: string; tone: 'ok' | 'warn' | 'bad' };
/** A long rest: how long it still takes, what Instagram answered and why, each said once. */
function restOf(run: Run, now: number): ScreenRest | undefined {
  if (!resting(run)) return undefined;
  const why = run.situation ?? 'pace';
  const { title, tone } = situation(why);
  const answered = refused(run, now);
  return {
    clock: countdown((run.until - now) / 1000),
    at: goesOnAt(run.until, now),
    ...(run.lists ? { then: listsNote(run.lists, now) } : {}),
    ...(answered ? { refused: answered } : {}),
    title,
    tone,
    words: [run.day && dayNote(run.day), reason(why)].filter(Boolean).join(' '),
  };
}

/** Over the empty page, when what Instagram asks is on another site. */
const ELSEWHERE = { opens: '직접 열기를 누르면 여기에 나옵니다', stays: '이 사이트는 앱에서 열지 않습니다' };

/** Everything the collect screen shows at this time. */
export function collecting(view: AppView, now: number) {
  const { run, engine } = view;
  const { photos } = engine;
  const pause = run.pause && run.pause.until > now ? run.pause : undefined;
  const busy = run.state === 'working' || run.state === 'waiting';
  const started = busy || run.state === 'paused' || run.state === 'needs_you';
  const choice = engine.choices.find((c) => c.name === engine.selected);
  // A run over all profiles is at one of them.
  const who = started && run.profile ? profileLabel(run.profile, run.folder) : choice?.name ? profileLabel(choice.name, choice.folder) : EVERYONE;
  const nothing = !engine.byHand && (engine.connection === 'needs_code' || (engine.choices.length < 2 && !started));
  const signIn = engine.instagram === 'needed';
  return {
    who,
    everyone: who === EVERYONE,
    face: engine.choices.find((c) => c.name && c.name === (started && run.profile ? run.profile : engine.selected))?.face,
    /** There is nobody to collect from yet. */
    nothing,
    signIn,
    pause,
    // After the work it stays as it ended, until something else is chosen.
    way: !nothing && !signIn && (started || (run.state === 'done' && Object.values(photos.counts).some((n) => n > 0))),
    writing: photos.now?.caption?.writing === true,
    title: nothing ? '새 사진 받기' : title(view, who),
    lead: nothing ? '켜 둔 프로필에서 새로 올라온 사진만 받아 NAS에 저장합니다.' : lead(view, now, pause, choice),
    notices: notices(view, now),
    rest: restOf(run, now),
    canStop: busy || ((run.state === 'paused' || run.state === 'needs_you') && !!engine.unfinished),
    // It sets only the hours aside. With a day that is full nothing would come of it.
    canSkip: run.state === 'waiting' && run.situation === 'hours' && !run.day,
    bar: bar(view, now, pause),
    ribbon: ribbon(view, pause),
    facts: engine.facts && factsOf(run, engine.facts, now),
    page: run.elsewhere && !(engine.byHand === 'open' && run.elsewhere.opens) ? ELSEWHERE[run.elsewhere.opens ? 'opens' : 'stays'] : signIn ? '직접 누르고 입력할 수 있습니다' : photos.now?.posted ? `${date(new Date(photos.now.posted))} 포스트` : who,
    pageDoing: pageDoing(run, photos, !!pause),
  };
}

/** What happens in the page above this line, from the same news as the way of the photos. */
function pageDoing(run: Run, photos: PhotosView, pause: boolean) {
  if (run.state !== 'working' || run.step === 'stop') return undefined;
  if (pause) return '쉬는 중';
  if (run.step === 'prepare') return '준비하는 중';
  if (run.step === 'find') return '포스트를 찾는 중';
  if (run.step === 'download' && photos.now?.step === 'downloading') return `${photos.now.slide}번째 사진을 받는 중`;
  if (run.step === 'open' || run.step === 'download') return '포스트를 여는 중';
  return run.step && '받은 사진을 확인하는 중';
}

/** Before the page is there: what is waited for and how far that is. */
export function opening(run: Run, engine: EngineView, who: string): { words: string; state: 'done' | 'now' | undefined }[] {
  const asked = run.state === 'working' || run.state === 'waiting';
  const claimed = run.found !== undefined;
  const steps = [
    { words: '서버와 연결했습니다', done: engine.connection === 'connected' },
    { words: claimed ? '서버에서 할 일을 받았습니다' : run.state === 'waiting' && run.situation ? situation(run.situation).title : '서버에서 할 일을 받는 중', done: claimed },
    { words: `인스타그램에서 ${who} 페이지를 여는 중`, done: false },
  ];
  const current = steps.findIndex((step) => !step.done);
  return steps.map(({ words, done }, index) => ({ words, state: done ? 'done' : asked && index === current ? 'now' : undefined }));
}

/** What is worth knowing about a profile beside its name. */
function lately(choice: Choice): string {
  if (choice.stopped) return choice.reached?.total ? `포스트 ${count(choice.reached.done)}/${count(choice.reached.total)}까지 받음` : '멈춘 곳부터 이어서 받기';
  if (choice.last) return `${ago(new Date(choice.last.at))} ${count(choice.last.saved)}장 저장`;
  if (choice.lastCheck !== undefined) return `${ago(new Date(choice.lastCheck))} 확인`;
  return choice.photos ? `${count(choice.photos)}장 저장됨` : '처음 수집';
}

/** The profiles to choose from, those that wait for something first. */
export function offered({ choices }: EngineView) {
  const { stopped, left, received } = byStanding(choices);
  const row = (section?: string) => (c: Choice) => ({
    id: c.name,
    label: c.name ? profileLabel(c.name, c.folder) : EVERYONE,
    group: !c.name,
    note: c.name || c.stopped ? lately(c) : `${count(choices.length - 1)}개`,
    avatar: c.face,
    section,
  });
  return [
    ...choices.filter((c) => !c.name).map(row()),
    ...stopped.map(row(`받다가 멈춘 프로필 ${count(stopped.length)}개`)),
    ...left.map(row(`받을 프로필 ${count(left.length)}개`)),
    ...received.map(row(`받은 프로필 ${count(received.length)}개`)),
  ];
}
