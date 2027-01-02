// What the tray, the Dock or taskbar and the notifications say for a view. Pure, so the
// rules of "Menu bar and notification area" are tested without a window.
import { atTime, count, countdown, profileLabel, until } from '../../../../ui/src/words/format';
import { inEachLanguage } from '../../../../ui/src/words/language';
import { PHOTO_CHOICES, situation, type Situation } from '../../../../ui/src/words/words';
import type { PhotoChoice, SpeedChange } from '../../../../server/generated/web-v1';
import { CLIENT_BUILD, PRODUCT_NAME, CLIENT_VERSION } from './release';
import type { AppView, Choice, Command, RefusalView, Run } from './view';
import { say } from './words/say';

export { SPEEDS, beginTitle, byDay, canAskToBegin, canSkipRest, isNight, closesBefore, developingNote, hoursNote, writtenTime, speedNote } from '../../../../ui/src/words/pace-words';
export { PHOTO_CHOICES };

/** Why a wait with a known end waits, in brackets behind that time. */
const RESTS = inEachLanguage<Partial<Record<Situation, string>>>(() => ({
  too_many_requests: say('protecting the account, because Instagram refused requests'),
  refused_elsewhere: say('protecting the account, because another computer was refused'),
  pace_day_lowered: say('resting, because the limit of the day is used up'),
  pace: say('protecting the account'),
  pace_day: say('resting, because the limit of the day is used up'),
  rest: say('a rest'),
  hours: say('outside your collecting hours'),
}));
/** `20:43에 자동으로 이어집니다 (계정 보호 중, 지금부터 7:58:12 남음)` */
export function goesOn(situation: Situation | undefined, when: number, now: number): string {
  const why = situation && RESTS[situation];
  return say('{goesOn} ({why}{left} left)', { goesOn: goesOnAt(when, now), why: why ? `${why}, ` : '', left: countdown((when - now) / 1000) });
}
/** Another computer has the next post, and may have the one after it, too. */
export const turnWait = (when: number, now: number) => say('Waiting for the turn of another computer. It continues {when} at the earliest ({left} left)', { when: atTime(new Date(when), new Date(now)), left: countdown((when - now) / 1000) });
/** The same time without the rest of it, for a place that shows a clock beside it. */
export const goesOnAt = (when: number, now: number) => say('It continues by itself {when}', { when: atTime(new Date(when), new Date(now)) });
/** What goes on then, when it is not the photos yet. */
export const listsNote = ({ postsFrom }: NonNullable<Run['lists']>, now: number) =>
  postsFrom === undefined ? say('It then continues reading the list of posts first.') : say('It then continues reading only the list of posts, and photos come from {when} on.', { when: until(new Date(postsFrom), new Date(now)) });
/** How much of the day is used up. It counts for the login, whatever profile is chosen. */
export const dayNote = ({ opened, most }: NonNullable<Run['day']>) => say('In the last 24 hours {opened} posts were opened, which uses up the {most} of a day.', { opened: count(opened), most: count(most) });
/** Where the owner answers what Instagram asks on another site. */
export const elsewhereNote = ({ site, opens }: NonNullable<Run['elsewhere']>) =>
  opens
    ? say('Instagram asks you to confirm on another site ({site}). Press ‘Open the Instagram page yourself’, and that page opens here so that you can finish it right away.', { site })
    : say('Instagram asks you to confirm on another site ({site}). To be safe, the app does not open that site. Sign in with the same account in the Instagram app or your web browser, confirm there, then press Continue.', { site });
/** Why the hours need not be set aside. */
export const onceNote = (day: NonNullable<Run['day']>, from: number, now = Date.now()) => say('{day} Even without the collecting hours, photos come only from {when} on.', { day: dayNote(day), when: until(new Date(from), new Date(now)) });
/** What a collection that is begun now can do, when it is not the photos yet. */
export function beginNote({ day, begins }: Pick<Run, 'day' | 'begins'>, now: number): string {
  if (!begins) return '';
  const time = (when: number) => until(new Date(when), new Date(now));
  const { listsFrom: lists, postsFrom: posts, rests } = begins;
  const why = day ? say('{day} Another profile does not change that.', { day: dayNote(day) }) : lists && !rests ? say('It is outside your collecting hours now.') : say('The app rests for a while to protect your account.');
  const then = !lists ? say('If you start now, it only reads the list of posts, and photos come from {when} on.', { when: time(posts) }) : lists < posts ? say('If you start now, it reads the list of posts from {lists} on, and photos come from {posts} on.', { lists: time(lists), posts: time(posts) }) : say('If you start now, it collects from {when} on.', { when: time(posts) });
  return `${why} ${then}`;
}
/** What Instagram answered. Only what was really received. */
export function refusalNote({ at, source, said, retryAfter, over }: RefusalView, now = Date.now()): string {
  const answer = source === 'notice' ? say('a page that says there are too many requests') : `HTTP 429 (Too Many Requests)${source === 'photo' ? say(', while getting a photo') : ''}`;
  const time = (when: number) => until(new Date(when), new Date(now));
  // It is not why the app rests now, so it must not read like news.
  if (over) return say('Last refused by Instagram: {when} ({answer}). This app was not refused since then.', { when: time(at), answer });
  return [say('Error from Instagram: {answer}', { answer }), said && `“${said}”`, say('received {when}', { when: atTime(new Date(at), new Date(now)) }), retryAfter && retryAfter > at && say('time given by Instagram: {when}', { when: time(retryAfter) })].filter(Boolean).join(' · ');
}
const choiceLabel = (choice: PhotoChoice) => PHOTO_CHOICES.find((c) => c.value === choice)!.label;
/** Work keeps the choice it began with, so with another one it is told when that begins to hold. */
export function choiceNote(work: PhotoChoice, running: boolean, everyone: boolean): string {
  const kept = say('the choice ‘{choice}’ from its start', { choice: choiceLabel(work) });
  return say('It counts {from}. {present}', { from: everyone ? say('from the next profile on') : say('from the next collection on'), present: running ? say('The profile that is being collected now keeps {kept} to its end.', { kept }) : say('Stopped work keeps {kept} when it continues.', { kept }) });
}
/** The same beside the work itself. */
export const workChoice = ({ choice }: AppView) => (choice?.note && choice.work ? say('Photos to collect: the choice ‘{choice}’ from its start.', { choice: choiceLabel(choice.work) }) : undefined);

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
      if (run.pause?.turn) return say('Another computer has its turn, continues {when} at the earliest', { when: atTime(new Date(run.pause.until), now) });
      if (run.pause) return say('Resting, continues {when}', { when: atTime(new Date(run.pause.until), now) });
      return `${who} ${run.postsTotal === undefined ? say('looking for posts') : say('posts {done}/{all}', { done: count(run.postsDone), all: count(run.postsTotal) })}`.trim();
    case 'paused':
      return run.closed ? say('It stopped when the app was closed') : say('It is paused');
    case 'waiting':
      return when ? say('Goes on {when}', { when: atTime(when, now) }) : say('Waiting for now');
    case 'needs_you':
      return situation(run.situation ?? 'sign_in').title;
    case 'done':
      return say('{count} new photo saved|{count} new photos saved', { count: count(view.saved) });
    case 'idle':
      return view.engine.connection !== 'connected' ? say('Check the connection to the server') : say('Nothing to do');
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
export const versionText = () => say('{version} (build {build})', { version: CLIENT_VERSION, build: CLIENT_BUILD });

/** At most eight entries. The first is a sentence about the present state. */
export function menuEntries(view: AppView, now = new Date()): MenuEntry[] {
  const { state } = view.run;
  const entries: MenuEntry[] = [
    { label: plainSentence(view, now) },
    { label: say('Open {product}', { product: PRODUCT_NAME }), action: 'open', apart: true },
  ];
  if (state === 'working' || state === 'waiting') entries.push({ label: say('Pause'), action: 'pause' });
  if ((state === 'paused' || state === 'needs_you') && view.engine.unfinished?.canResume !== false)
    entries.push({ label: say('Continue'), action: 'resume' });
  if (state === 'waiting') entries.push({ label: say('Do not continue by itself'), action: 'cancel-wait' });
  if (state === 'idle' || state === 'done') entries.push({ label: say('Get new photos'), action: 'collect' });
  entries.push(
    { label: say('Gallery'), action: 'server-screen', apart: true },
    { label: say('Settings'), action: 'settings' },
    { label: say('Version {version}', { version: versionText() }), apart: true },
    { label: say('Quit'), action: 'quit' },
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

/**
 * When a long run has ended, which its owner can turn off. What the owner has to do is told by
 * `main/alarms.ts`. The time of a run is that of its profile, so that of several profiles in turn is
 * counted here. Call it with every view.
 */
export function longRuns() {
  let worked = 0;
  let looked: number | undefined;
  return (before: AppView, after: AppView, now = Date.now()) => {
    const works = before.run.state === 'working';
    if (works && looked !== undefined) worked += now - looked;
    looked = now;
    const all = worked;
    if (after.run.state === 'done' || after.run.state === 'idle') worked = 0;
    if (!after.settings.notify || after.run.state !== 'done' || !works) return undefined;
    const { startedAt = now, elapsed = 0 } = before.run;
    if (Math.max(all, elapsed + now - startedAt) > LONG_RUN)
      return { title: say('Collecting has ended'), body: say('{count} new photo was saved|{count} new photos were saved', { count: count(after.saved) }) };
    return undefined;
  };
}

/** The computer is kept awake only while work really runs. */
export const keepsAwake = ({ run, trial }: Pick<AppView, 'run' | 'trial'>) => run.state === 'working' || trial?.state === 'looking';

/** The one thing to do next, for the large button and its key. Nothing while no profile is known. */
export function mainAction({ run, engine }: AppView): { label: string; icon: 'pause' | 'play' | 'rotate-ccw'; command: Command; off: boolean } | undefined {
  if (run.state === 'working' || run.state === 'waiting')
    return { label: run.step === 'stop' ? say('Stopping') : say('Pause'), icon: 'pause', command: { type: 'pause' }, off: run.step === 'stop' };
  const off = engine.connection !== 'connected' || engine.switching;
  if (engine.unfinished?.canRetry) return { label: say('Try again'), icon: 'rotate-ccw', command: { type: 'retry' }, off };
  if (engine.unfinished) return { label: say('Continue'), icon: 'play', command: { type: 'resume' }, off: off || !engine.unfinished.canResume };
  if (run.state === 'paused') return { label: say('Continue'), icon: 'play', command: { type: 'resume' }, off: true };
  if (engine.connection === 'needs_code' || (engine.connection === 'connected' && engine.choices.length < 2)) return undefined;
  return { label: say('Get new photos'), icon: 'play', command: { type: 'collect' }, off };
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
export function collectedNow({ engine: { choices, chosen: own, drawn, selected } }: AppView): { kind: 'chosen' | 'all' | 'one'; done: Choice[]; left: Choice[] } {
  const chosen = own ?? drawn;
  if (!chosen) {
    const { stopped, left, received } = byStanding(choices);
    return { kind: selected === '' ? 'all' : 'one', done: received, left: [...stopped, ...left] };
  }
  const of = (names: readonly string[]) => names.map((name) => choices.find((choice) => choice.name === name) ?? { name });
  return { kind: 'chosen', done: of(chosen.names.filter((name) => !chosen.left.includes(name))), left: of(chosen.left) };
}

/** Work goes on here, or rests. Another profile is then asked about first. */
export const holding = ({ state }: AppView['run']) => state === 'working' || state === 'waiting';

/** Nothing goes on, and only the owner's press begins it. */
export const standsStill = ({ state }: AppView['run']) => state === 'paused' || state === 'idle' || state === 'done';

/** What taking up another profile does with the present work. */
export const changing = ({ until }: AppView['run']) =>
  say('The current work is kept as it is and can continue later.{rest}', { rest: until === undefined ? '' : say(' All computers share the rest, so the new profile is collected after it, too.') });

/** How many things of the server are not as they should be, for the menu. */
export function worries(health: AppView['health']) {
  if (!health) return 0;
  const parts = health.parts.filter(({ tone }) => tone === 'bad').length;
  return Math.max(parts, health.problems.length);
}

/** The change of a limit or an hour as the app's own requests. */
export function paceCommands({ speed, hours, free, day, count: counted, begin_now: begin }: SpeedChange): Command[] {
  const time = (until: string) => Date.parse(until);
  return [
    ...(speed ? [{ type: 'speed', speed } as const] : []),
    ...(hours ? [{ type: 'hours', ...hours } as const] : []),
    ...(free ? [{ type: 'free', until: typeof free === 'string' ? free : time(free.until) } as const] : []),
    ...(day ? [{ type: 'day-limit', until: typeof day === 'string' ? day : time(day.until) } as const] : []),
    ...(counted ? [{ type: 'count-anew' } as const] : []),
    ...(begin ? [{ type: 'begin-now' } as const] : []),
  ];
}
