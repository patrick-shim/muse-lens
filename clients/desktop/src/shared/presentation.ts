// What the tray, the Dock or taskbar and the notifications say for a view. Pure, so the
// rules of "Menu bar and notification area" are tested without a window.
import { count, profileLabel, until } from '../../../../ui/src/format';
import { situation } from '../../../../ui/src/words';
import type { PhotoChoice } from '../../../../server/generated/web-v1';
import { PRODUCT_BUILD, PRODUCT_NAME, PRODUCT_VERSION } from './release';
import type { AppView, Command, Run, SpeedView } from './view';

/** Which photos are saved, in the words of the settings. */
export const PHOTO_CHOICES = [
  { value: 'any_trace', label: '조금이라도 보이면 모두' },
  { value: 'person', label: '사람이 있는 사진' },
] as const;
/** How fast is collected, in the words of the settings. */
export const SPEEDS = [
  { value: 'slow', label: '천천히' },
  { value: 'normal', label: '보통' },
  { value: 'fast', label: '빠르게' },
] as const;
const spell = (minutes: number) => [minutes >= 60 ? `${Math.floor(minutes / 60)}시간` : '', minutes % 60 ? `${minutes % 60}분` : ''].filter(Boolean).join(' ');
/** What the chosen speed means. The numbers are the server's. */
export function speedNote({ speed, offers }: SpeedView): string {
  const offer = offers.find((o) => o.speed === speed);
  const time = offer ? `포스트 100개에 약 ${spell(offer.minutes_for_100_posts)}, 하루 최대 ${count(offer.posts_a_day)}개입니다.` : '';
  return `${time}${speed === 'fast' ? ' 인스타그램이 요청을 잠시 막을 가능성이 더 큽니다.' : ''}`.trim();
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

export type MenuAction = 'open' | 'pause' | 'resume' | 'collect' | 'cancel-wait' | 'gallery' | 'settings' | 'quit';
export type MenuEntry = { label: string; action?: MenuAction };

/** The one way the version is written. `release.json` holds both numbers. */
export const versionText = `${PRODUCT_VERSION} (빌드 ${PRODUCT_BUILD})`;

/** At most eight entries. The first is a sentence about the present state. */
export function menuEntries(view: AppView, now = new Date()): MenuEntry[] {
  const { state } = view.run;
  const entries: MenuEntry[] = [
    { label: sentence(view, now) },
    { label: `${PRODUCT_NAME} 열기`, action: 'open' },
  ];
  if (state === 'working' || state === 'waiting') entries.push({ label: '일시정지', action: 'pause' });
  if ((state === 'paused' || state === 'needs_you') && view.engine.unfinished?.canResume !== false)
    entries.push({ label: '계속', action: 'resume' });
  if (state === 'waiting') entries.push({ label: '자동으로 이어서 하기 취소', action: 'cancel-wait' });
  if (state === 'idle' || state === 'done') entries.push({ label: '새 사진 받기', action: 'collect' });
  entries.push(
    { label: '갤러리', action: 'gallery' },
    { label: '설정', action: 'settings' },
    { label: `버전 ${versionText}` },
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

/** Only when the owner has to do something, and when a long run has ended. No photo. */
export function notification(before: AppView, after: AppView, now = Date.now()) {
  if (after.run.state === 'needs_you' && before.run.state !== 'needs_you') {
    const words = situation(after.run.situation ?? 'sign_in');
    return { title: words.title, body: words.youCan ?? words.doing };
  }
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
