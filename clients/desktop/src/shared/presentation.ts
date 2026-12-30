// What the tray, the Dock or taskbar and the notifications say for a view. Pure, so the
// rules of "Menu bar and notification area" are tested without a window.
import { count, countdown, profileLabel, until } from '../../../../ui/src/words/format';
import { PHOTO_CHOICES, situation, type Situation } from '../../../../ui/src/words/words';
import type { PhotoChoice, SpeedChange } from '../../../../server/generated/web-v1';
import { CLIENT_BUILD, PRODUCT_NAME, CLIENT_VERSION } from './release';
import type { AppView, Choice, Command, RefusalView, Run } from './view';

export { SPEEDS, hoursNote, writtenTime, speedNote } from '../../../../ui/src/words/pace-words';
export { PHOTO_CHOICES };

/** Why a wait with a known end waits, in brackets behind that time. */
const RESTS: Partial<Record<Situation, string>> = {
  too_many_requests: '인스타그램이 막아 계정 보호 중',
  pace_day_lowered: '하루 양을 다 받아 앱이 쉬는 중',
  pace: '계정 보호 중',
  pace_day: '하루 양을 다 받아 앱이 쉬는 중',
  rest: '잠깐 쉬는 중',
  hours: '정해 둔 쉬는 시간',
};
/** `20:43에 자동으로 이어집니다 (계정 보호 중, 지금부터 7:58:12 남음)` */
export function goesOn(situation: Situation | undefined, when: number, now: number): string {
  const why = situation && RESTS[situation];
  return `${goesOnAt(when, now)} (${why ? `${why}, ` : ''}지금부터 ${countdown((when - now) / 1000)} 남음)`;
}
/** The same time without the rest of it, for a place that shows a clock beside it. */
export const goesOnAt = (when: number, now: number) => `${until(new Date(when), new Date(now))}에 자동으로 이어집니다`;
/** What goes on then, when it is not the photos yet. */
export const listsNote = ({ postsFrom }: NonNullable<Run['lists']>, now: number) =>
  postsFrom === undefined ? '이때는 포스트 목록부터 이어서 읽습니다.' : `이때는 포스트 목록만 이어서 읽고, 사진은 ${until(new Date(postsFrom), new Date(now))}부터 받습니다.`;
/** How much of the day is used up. It counts for the login, whatever profile is chosen. */
export const dayNote = ({ opened, most }: NonNullable<Run['day']>) => `최근 24시간에 포스트 ${count(opened)}개를 열어 하루 양 ${count(most)}개를 다 썼습니다.`;
/** Where the owner answers what Instagram asks on another site. */
export const elsewhereNote = ({ site, opens }: NonNullable<Run['elsewhere']>) =>
  opens
    ? `인스타그램이 다른 사이트(${site})에서 확인하라고 합니다. 인스타그램 화면 직접 열기를 누르면 그 화면이 여기에 열려 바로 마칠 수 있습니다.`
    : `인스타그램이 다른 사이트(${site})에서 확인하라고 합니다. 앱은 안전을 위해 이 사이트를 열지 않습니다. 인스타그램 앱이나 쓰시는 웹브라우저에서 같은 계정으로 로그인해 확인을 마친 뒤 계속을 눌러 주세요.`;
/** Why the hours need not be set aside. */
export const onceNote = (day: NonNullable<Run['day']>, from: number, now = Date.now()) => `${dayNote(day)} 쉬는 시간을 건너뛰어도 사진은 ${until(new Date(from), new Date(now))}부터 받습니다.`;
/** What a collection that is begun now can do, when it is not the photos yet. */
export function beginNote({ day, begins }: Pick<Run, 'day' | 'begins'>, now: number): string {
  if (!begins) return '';
  const time = (when: number) => until(new Date(when), new Date(now));
  const { listsFrom: lists, postsFrom: posts, rests } = begins;
  const why = day ? `${dayNote(day)} 프로필을 바꿔도 같습니다.` : lists && !rests ? '지금은 정해 둔 쉬는 시간입니다.' : '계정을 지키려고 앱이 잠시 쉬는 중입니다.';
  const then = !lists ? `지금 시작하면 포스트 목록만 읽고, 사진은 ${time(posts)}부터 받습니다.` : lists < posts ? `지금 시작하면 포스트 목록은 ${time(lists)}부터 읽고, 사진은 ${time(posts)}부터 받습니다.` : `지금 시작하면 ${time(posts)}부터 받습니다.`;
  return `${why} ${then}`;
}
/** What Instagram answered. Only what was really received. */
export function refusalNote({ at, source, said, retryAfter, over }: RefusalView, now = Date.now()): string {
  const answer = source === 'notice' ? '요청이 너무 많다는 안내 화면' : `HTTP 429 (Too Many Requests)${source === 'photo' ? ', 사진을 받을 때' : ''}`;
  const time = (when: number) => until(new Date(when), new Date(now));
  // It is not why the app rests now, so it must not read like news.
  if (over) return `인스타그램이 마지막으로 막은 때: ${time(at)} (${answer}). 이 앱에서 그 뒤로 막힌 적은 없습니다.`;
  return [`인스타그램에서 받은 오류: ${answer}`, said && `“${said}”`, `${time(at)}에 받음`, retryAfter && retryAfter > at && `인스타그램이 말한 시각 ${time(retryAfter)}`].filter(Boolean).join(' · ');
}
const choiceLabel = (choice: PhotoChoice) => PHOTO_CHOICES.find((c) => c.value === choice)!.label;
/** Work keeps the choice it began with, so with another one it is told when that begins to hold. */
export function choiceNote(work: PhotoChoice, running: boolean, everyone: boolean): string {
  const kept = `시작할 때 고른 ‘${choiceLabel(work)}’ 기준`;
  return `${everyone ? '다음 프로필부터' : '다음 수집부터'} 적용됩니다. ${running ? `지금 받는 프로필은 ${kept}으로 끝까지 받습니다.` : `멈춘 일을 이어서 받으면 ${kept}을 그대로 씁니다.`}`;
}
/** The same beside the work itself. */
export const workChoice = ({ choice }: AppView) => (choice?.note && choice.work ? `받을 사진은 시작할 때 고른 ‘${choiceLabel(choice.work)}’ 기준입니다.` : undefined);

export type IconForm = 'idle' | 'working' | 'waiting' | 'needs-you';

export function iconForm(run: Run): IconForm {
  if (run.state === 'working') return 'working';
  if (run.state === 'needs_you') return 'needs-you';
  if (run.state === 'paused' || run.state === 'waiting') return 'waiting';
  return 'idle';
}

export function sentence(view: AppView, now = new Date()): string {
  const { run } = view;
  const who = run.profile ? profileLabel(run.profile, run.folder) : '';
  const when = run.until === undefined ? undefined : new Date(run.until);
  switch (run.state) {
    case 'working':
      if (run.pause) return `쉬는 중, ${until(new Date(run.pause.until), now)}에 이어서 합니다`;
      return `${who} ${run.postsTotal === undefined ? '포스트 찾는 중' : `포스트 ${count(run.postsDone)}/${count(run.postsTotal)}`}`.trim();
    case 'paused':
      return '일시정지했습니다';
    case 'waiting':
      return when ? `${until(when, now)}에 이어서 합니다` : '기다리고 있습니다';
    case 'needs_you':
      return situation(run.situation ?? 'sign_in').title;
    case 'done':
      return `새 사진 ${count(view.saved)}장을 저장했습니다`;
    case 'idle':
      return view.engine.connection !== 'connected' ? '서버 연결을 확인해 주세요' : '할 일이 없습니다';
  }
}

/** The same for the menu bar and the area beside the clock, which others see, too: it names nobody. */
export const plainSentence = (view: AppView, now = new Date()) => sentence({ ...view, run: withoutName(view.run) }, now);
function withoutName({ profile: _, folder: _folder, ...run }: Run): Run {
  return run;
}

export type MenuAction = 'open' | 'pause' | 'resume' | 'collect' | 'cancel-wait' | 'server-screen' | 'settings' | 'quit';
/** `apart` draws a line above it. */
export type MenuEntry = { label: string; action?: MenuAction; apart?: true };

/** The one way the version is written. `release.json` holds both numbers. */
export const versionText = `${CLIENT_VERSION} (빌드 ${CLIENT_BUILD})`;

/** At most eight entries. The first is a sentence about the present state. */
export function menuEntries(view: AppView, now = new Date()): MenuEntry[] {
  const { state } = view.run;
  const entries: MenuEntry[] = [
    { label: plainSentence(view, now) },
    { label: `${PRODUCT_NAME} 열기`, action: 'open', apart: true },
  ];
  if (state === 'working' || state === 'waiting') entries.push({ label: '일시정지', action: 'pause' });
  if ((state === 'paused' || state === 'needs_you') && view.engine.unfinished?.canResume !== false)
    entries.push({ label: '계속', action: 'resume' });
  if (state === 'waiting') entries.push({ label: '자동으로 이어서 하기 취소', action: 'cancel-wait' });
  if (state === 'idle' || state === 'done') entries.push({ label: '새 사진 받기', action: 'collect' });
  entries.push(
    { label: '갤러리', action: 'server-screen', apart: true },
    { label: '설정', action: 'settings' },
    { label: `버전 ${versionText}`, apart: true },
    { label: '종료', action: 'quit' },
  );
  return entries;
}

/** 0 to 1 for the Dock and the taskbar, -1 to take the bar away. 2 is unknown. */
export function progressShare(run: Run): number {
  if (run.state === 'idle' || run.state === 'done') return -1;
  if (run.postsTotal === undefined || run.postsTotal <= 0) return 2;
  return Math.min(1, run.postsDone / run.postsTotal);
}

const LONG_RUN = 10 * 60 * 1000;

/** When a long run has ended, which its owner can turn off. What the owner has to do is told by `main/alarms.ts`. */
export function longRunEnded(before: AppView, after: AppView, now = Date.now()) {
  if (after.settings.notify && after.run.state === 'done' && before.run.state === 'working') {
    const { startedAt = now, elapsed = 0 } = before.run;
    if (elapsed + now - startedAt > LONG_RUN)
      return { title: '수집이 끝났습니다', body: `새 사진 ${count(after.saved)}장을 저장했습니다.` };
  }
  return undefined;
}

/** The computer is kept awake only while work really runs. */
export const keepsAwake = ({ run, trial }: Pick<AppView, 'run' | 'trial'>) => run.state === 'working' || trial?.state === 'looking';

/** The one thing to do next, for the large button and its key. Nothing while no profile is known. */
export function mainAction({ run, engine }: AppView): { label: string; icon: 'pause' | 'play' | 'rotate-ccw'; command: Command; off: boolean } | undefined {
  if (run.state === 'working' || run.state === 'waiting')
    return { label: run.step === 'stop' ? '멈추는 중' : '일시정지', icon: 'pause', command: { type: 'pause' }, off: run.step === 'stop' };
  const off = engine.connection !== 'connected' || engine.switching;
  if (engine.unfinished?.canRetry) return { label: '다시 시도', icon: 'rotate-ccw', command: { type: 'retry' }, off };
  if (engine.unfinished) return { label: '계속', icon: 'play', command: { type: 'resume' }, off: off || !engine.unfinished.canResume };
  if (run.state === 'paused') return { label: '계속', icon: 'play', command: { type: 'resume' }, off: true };
  if (engine.connection === 'needs_code' || (engine.connection === 'connected' && engine.choices.length < 2)) return undefined;
  return { label: '새 사진 받기', icon: 'play', command: { type: 'collect' }, off };
}

/**
 * The profiles by how they stand: work that was stopped, those that are to be received, and those
 * that are received, the newest first. Received once is received, until work on it stands still again.
 */
export function byStanding(choices: readonly Choice[]): Record<'stopped' | 'left' | 'received', Choice[]> {
  const named = choices.filter((choice) => choice.name);
  return {
    stopped: named.filter((choice) => choice.stopped),
    left: named.filter((choice) => !choice.stopped && choice.lastCheck === undefined),
    received: named.filter((choice) => !choice.stopped && choice.lastCheck !== undefined).sort((a, b) => b.lastCheck! - a.lastCheck!),
  };
}

/**
 * The profiles of the present collection: those that were chosen together in their order, or all.
 * `left` has the present one, too. Whoever of them is no choice any more stays by its name.
 */
export function collectedNow({ engine: { choices, chosen, selected } }: AppView): { kind: 'chosen' | 'all' | 'one'; done: Choice[]; left: Choice[] } {
  if (!chosen) {
    const { stopped, left, received } = byStanding(choices);
    return { kind: selected === '' ? 'all' : 'one', done: received, left: [...stopped, ...left] };
  }
  const of = (names: readonly string[]) => names.map((name) => choices.find((choice) => choice.name === name) ?? { name });
  return { kind: 'chosen', done: of(chosen.names.filter((name) => !chosen.left.includes(name))), left: of(chosen.left) };
}

/** Work goes on here, or rests. Another profile is then asked about first. */
export const holding = ({ state }: AppView['run']) => state === 'working' || state === 'waiting';

/** What taking up another profile does with the present work. */
export const changing = ({ until }: AppView['run']) =>
  `지금 일은 여기까지 보관하고, 나중에 이어서 받습니다.${until === undefined ? '' : ' 쉬는 시간은 모든 컴퓨터가 함께 쓰므로, 새 프로필도 그 시간이 지난 뒤에 받습니다.'}`;

/** How many things of the server are not as they should be, for the menu. */
export function worries(health: AppView['health']) {
  if (!health) return 0;
  const parts = health.parts.filter(({ tone }) => tone === 'bad').length;
  return Math.max(parts, health.problems.length);
}

/** The change of a limit or an hour as the app's own requests. */
export function paceCommands({ speed, hours, free, day, count: counted }: SpeedChange): Command[] {
  const time = (until: string) => Date.parse(until);
  return [
    ...(speed ? [{ type: 'speed', speed } as const] : []),
    ...(hours ? [{ type: 'hours', ...hours } as const] : []),
    ...(free ? [{ type: 'free', until: typeof free === 'string' ? free : time(free.until) } as const] : []),
    ...(day ? [{ type: 'day-limit', until: typeof day === 'string' ? day : time(day.until) } as const] : []),
    ...(counted ? [{ type: 'count-anew' } as const] : []),
  ];
}
