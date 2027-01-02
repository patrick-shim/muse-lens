// What the collect screen says for a view: words, numbers and marks, and no elements. How it is
// drawn is up to the renderer, so its looks may change without touching what it tells.
import { ago, atTime, count, countdown, date, lasting, profileLabel, until } from '../../../../ui/src/words/format';
import type { IconName } from '../../../../ui/src/base/icon-paths';
import { inEachLanguage } from '../../../../ui/src/words/language';
import { reason, situation, type Situation } from '../../../../ui/src/words/words';
import { beginNote, byStanding, canAskToBegin, canSkipRest, dayNote, elsewhereNote, goesOn, goesOnAt, listsNote, mainAction, refusalNote, standsStill, turnWait, workChoice } from './presentation';
import type { AppView, Choice, Command, EngineView, Facts, Missed, Pause, PhotoStage, PhotoStep, PhotosView, Run, Step } from './view';
import { say } from './words/say';

const everyone = () => say('All profiles that are on');

const DOING = inEachLanguage<Record<Step, { words: string; stage?: PhotoStage }>>(() => ({
  prepare: { words: say('Getting ready to start') },
  find: { words: say('Looking through the list of posts') },
  open: { words: say('Opening posts') },
  download: { words: say('Downloading photos'), stage: 'download' },
  compare: { words: say('Checking whether the photo is there already'), stage: 'compare' },
  person: { words: say('Checking for people'), stage: 'person' },
  send: { words: say('Saving photos'), stage: 'nas' },
  check: { words: say('Checking that they were saved well'), stage: 'nas' },
  stop: { words: say('Finishing the current photo, then stopping') },
}));

/** What happens, or happened, to one photo. */
export const RESULT = inEachLanguage<Record<PhotoStep, { words: string; icon: IconName }>>(() => ({
  downloading: { words: say('Downloading photos'), icon: 'save' },
  comparing: { words: say('Checking whether the photo is there already'), icon: 'copy-check' },
  person: { words: say('Checking for people'), icon: 'scan-face' },
  sending: { words: say('Saving this photo'), icon: 'hard-drive' },
  sent: { words: say('Saved'), icon: 'hard-drive' },
  kept: { words: say('Not saved again, because it is there already'), icon: 'copy-check' },
  no_person: { words: say('Not saved, because nobody is in it'), icon: 'scan-face' },
}));

/** What a photo goes through, in this order. */
const WAY = inEachLanguage<readonly { stage: PhotoStage; label: string; short: string; icon: IconName; work?: 'scan' | 'match' }[]>(() => [
  { stage: 'download', label: say('Download'), short: say('Get'), icon: 'save' },
  { stage: 'person', label: say('People check'), short: say('People'), icon: 'scan-face', work: 'scan' },
  { stage: 'compare', label: say('Duplicate check'), short: say('Duplicates'), icon: 'copy-check', work: 'match' },
  { stage: 'nas', label: say('Save'), short: say('Save'), icon: 'hard-drive' },
  { stage: 'caption', label: say('Write caption'), short: say('Caption'), icon: 'sparkles' },
]);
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
  if (engine.switching) return say('Putting the current work aside');
  if (engine.byHand === 'open') return say('You are using the Instagram page yourself');
  if (run.situation === 'sign_in' || (engine.instagram === 'needed' && run.state !== 'needs_you')) return say('Please sign in to Instagram');
  switch (run.state) {
    case 'working':
      return say('Getting new photos from {who}', { who });
    case 'waiting':
      return run.until === undefined ? say('{who}: waiting', { who }) : say('{who}: resting for a while', { who });
    case 'paused':
      return run.closed ? say('{who}: stopped halfway', { who }) : say('{who}: paused', { who });
    case 'needs_you':
      return say('{who}: needs you', { who });
    case 'done':
      return captionsLeft(run, engine.photos) > 0 ? say('{who}: writing captions', { who }) : who;
    default:
      return who;
  }
}

/** How far it is, in one sentence. */
function reached(run: Run) {
  if (run.postsTotal !== undefined) return say('Posts checked: {done} of {all}.', { all: count(run.postsTotal), done: count(run.postsDone) });
  return run.found ? say('Posts found so far: {found}.{more}', { found: count(run.found), more: run.state === 'working' ? say(' Scrolling down to see whether there are more.') : '' }) : '';
}

const known = (choice?: Choice) =>
  [
    choice?.photos === undefined ? '' : choice.photos === 0 ? say('No photos collected yet') : say('Saved photos: {photos}', { photos: count(choice.photos) }),
    choice?.lastCheck === undefined ? '' : say('Last check {ago}', { ago: ago(new Date(choice.lastCheck)) }),
  ]
    .filter(Boolean)
    .join(' · ');

/** What Instagram answered, while that is why the work rests. */
function refused({ refusal, situation, pause }: Run, now: number) {
  if (refusal) return refusalNote(refusal, now);
  return (pause?.situation ?? situation) === 'too_many_requests' ? say('This computer has no record of what Instagram answered.') : '';
}

/** One line of what goes on: `now` is the main one, `resting` the same during a rest, `next` stands beside it, and `refused` is what Instagram answered. */
export type Line = { as: 'text' | 'now' | 'resting' | 'next' | 'refused'; words: string };
const lines = (...all: [Line['as'], string | false | undefined][]): Line[] => all.flatMap(([as, words]) => (words ? [{ as, words }] : []));

const MISSED = inEachLanguage<Partial<Record<Situation, string>>>(() => ({
  profile_private: say('private'),
  profile_gone: say('not on Instagram'),
  profile_off: say('turned off'),
  problem: say('the stopped work cannot continue'),
  server_disagrees: say('does not match the records of the server'),
  profile_replaced: say('may be another person'),
  list_unread: say('the list could not be read'),
  posts_unread: say('the posts could not be read'),
  other_computer: say('another computer was collecting it'),
}));
/** So many are named. The others are in the history. */
const NAMED = 5;
/** After a collection of all: the ones that it could not collect from. */
function missedNote(missed: readonly Missed[]) {
  const names = missed.slice(0, NAMED).map((one) => `${one.name}(${MISSED[one.situation] ?? situation(one.situation).title})`);
  return say(' Profiles that could not be collected: {count}: {names}{more}. All others were checked.', { count: count(missed.length), names: names.join(', '), more: missed.length > NAMED ? say(' and others') : '' });
}

/** Where the present profile stands among all of them. */
const turnNote = (left: number) => (left > 0 ? say('All profiles are being collected. First the stopped ones continue ({count}), then the rest.', { count: count(left) }) : say('All profiles are being collected. The rest come after this one.'));

/** The profiles that were chosen together, while it is about them. */
function chosenNote({ run, engine: { chosen, choices } }: AppView) {
  if (!chosen) return undefined;
  const { at, all, over } = chosen;
  if (over) return run.state === 'done' ? say('All chosen profiles have had their turn ({all}). ', { all: count(all) }) : undefined;
  if (run.state === 'working') return at < all ? say('This is number {at} of the {all} chosen profiles. The next one comes after it.', { all: count(all), at: count(at) }) : say('This is the last of the {all} chosen profiles.', { all: count(all) });
  return choices.length ? say('{left} of the {all} chosen profiles are left. ', { all: count(all), left: count(all - at + 1) }) : undefined;
}

/** Where the present profile stands among those that the server drew. */
const drawnNote = ({ engine: { drawn } }: AppView) =>
  drawn && say('Number {at} of the {all} profiles drawn for this computer. After up to 50 posts the next one has its turn.', { at: count(drawn.at), all: count(drawn.names.length) });

/** The profile that went to the end of the chosen, while another one is collected. */
const laterNote = ({ engine: { chosen } }: AppView) =>
  chosen?.later && say('Posts collected from {name}: {posts}. The {left} that are left are collected at its next turn.', { name: chosen.later.name, posts: count(chosen.later.posts), left: count(chosen.later.left) });

/** What stands under the title: one sentence, or lines while something goes on or stands still. */
function lead(view: AppView, now: number, pause: Pause | undefined, choice: Choice | undefined): string | Line[] {
  const { run, engine } = view;
  const chosen = workChoice(view);
  const far = reached(run);
  const { length: stopped } = byStanding(engine.choices).stopped;
  if (engine.byHand === 'open' && run.elsewhere && !run.elsewhere.opens) return elsewhereNote(run.elsewhere);
  if (engine.byHand === 'open') return say('The app does not touch this page now. Press Done when you have finished.{then} If it is not used for 10 minutes, the app takes it back.', { then: engine.afterHand ? say(' The app then continues with its work.') : '' });
  if (run.state === 'working')
    return lines(
      ['text', chosenNote(view)],
      ['text', laterNote(view)],
      ['text', drawnNote(view)],
      ['text', engine.inTurn !== undefined && turnNote(engine.inTurn)],
      ['text', far],
      pause ? ['resting', pause.turn ? turnWait(pause.until, now) : goesOn(pause.situation, pause.until, now)] : ['now', run.restsUntil !== undefined && run.restsUntil > now && run.step !== 'stop' ? say('Checking how much of the rest is left') : DOING[run.step ?? 'prepare'].words],
      ['refused', pause && refused(run, now)],
      ['text', chosen],
      ['next', !pause && run.next !== undefined && run.next - now >= 1000 && say('Next action in {time}', { time: lasting((run.next - now) / 1000) })],
    );
  if (run.state === 'waiting' && run.until !== undefined)
    // The clock below it says the rest.
    return far;
  if (run.state === 'paused') {
    const rests = run.restsUntil !== undefined && run.restsUntil > now ? say('rests until {when} and then ', { when: until(new Date(run.restsUntil), new Date(now)) }) : '';
    return say('{chosen}{far} When you press Continue, it {rests}continues where it stopped. {work}', { chosen: chosenNote(view) ?? '', far, rests, work: chosen ?? '' });
  }
  if (run.state === 'done') {
    const left = captionsLeft(run, engine.photos);
    return `${chosenNote(view) ?? ''}${view.saved > 0 ? say('{count} new photo was saved.|All {count} new photos were saved.', { count: count(view.saved) }) : say('There are no new photos.')}${left > 0 ? say(' Captions left: {count}. They continue even if you close the app.', { count: count(left) }) : ''}${engine.missed ? missedNote(engine.missed) : ''}`;
  }
  if (run.state === 'needs_you') return lines(['text', say('All collected photos are safe.')], ['refused', refused(run, now)]);
  if (run.state === 'waiting') return `${far} ${run.triesAt !== undefined && run.triesAt > now ? say('It tries again by itself {when}.', { when: atTime(new Date(run.triesAt), new Date(now)) }) : say('It continues by itself as soon as it can.')}`;
  if (engine.unfinished) return say('Some work stopped halfway. Press Continue to go on where it stopped.');
  if (engine.selected) return known(choice) || say('It finds only new photos that you do not have yet, and saves them.');
  return say('It collects only new photos, one profile after another. Profiles: {profiles}.{stopped}', { profiles: count(engine.choices.length - 1), stopped: stopped > 0 ? say(' First the stopped ones continue ({count}).', { count: count(stopped) }) : '' });
}

/** The bar below the title. Never one that only moves: a rest runs out, posts fill up, and before that there is none. */
function bar({ run, engine: { photos } }: AppView, now: number, pause: Pause | undefined) {
  const left = captionsLeft(run, photos);
  if (pause) return { label: say('Rest'), value: Math.max(0, pause.until - now), max: pause.until - pause.from, still: true };
  if (left > 0) return { label: say('Captions written'), value: photos.counts.captioned, max: photos.counts.captioned + left, still: !photos.now?.caption?.writing };
  return { label: say('Posts checked'), value: run.postsDone, max: run.postsTotal ?? 1, still: run.state !== 'working' };
}

/** The way of the photos: its stages with their numbers, and what fell out of it. */
function ribbon({ run, engine: { photos } }: AppView, pause: Pause | undefined) {
  const { counts } = photos;
  const writing = photos.now?.caption?.writing === true;
  const through: Record<PhotoStage, number> = { download: counts.downloaded, person: counts.checked, compare: counts.compared, nas: counts.saved, caption: counts.captioned };
  return {
    running: (run.state === 'working' && !pause && run.step !== 'stop') || writing,
    lit: run.state === 'working' || run.state === 'waiting' || writing,
    active: run.state === 'working' && !pause ? DOING[run.step ?? 'prepare'].stage : undefined,
    ahead: run.state === 'working' ? Math.max(0, (run.postsTotal ?? run.found ?? 0) - run.postsDone) : 0,
    stages: wayOf(photos).map(({ stage, label, icon, work }) => ({ id: stage, label, icon, work, count: through[stage], ...(stage === 'caption' ? { left: photos.uncaptioned } : {}) })),
    drops: [
      { label: say('Photos without people'), count: counts.noPerson, detail: say('Not saved'), stage: 'person', why: say('No people') },
      { label: say('Photos you have already'), count: counts.kept, detail: say('Not saved again'), stage: 'compare', why: say('There already'), known: true },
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
    spent > 0 && { label: say('Time spent'), value: countdown(spent / 1000), first: true },
    facts.left !== undefined && facts.left > 0 && { label: say('Posts left'), value: say('{posts}{more}', { posts: count(facts.left), more: facts.more ? say(' or more') : '' }), first: true },
    working && run.finish !== undefined && { label: say('Ends'), value: say('about {when}', { when: until(new Date(run.finish)) }), first: true },
    working &&
      !run.pause &&
      (run.next ?? 0) < now &&
      facts.heard !== undefined &&
      now - facts.heard > SILENT && { label: say('Last news'), value: ago(new Date(facts.heard)), tone: 'warn' },
    facts.failed > 0 && { label: say('Photos not collected'), value: say('{photos}', { photos: count(facts.failed) }), tone: 'bad' },
    facts.before > 0 && { label: say('Posts from before'), value: say('{posts}', { posts: count(facts.before) }) },
    facts.later > 0 && { label: say('Posts to look at later'), value: say('{posts}', { posts: count(facts.later) }) },
    !!facts.nextTurn && { label: say('Posts for the next turn'), value: say('{posts}', { posts: count(facts.nextTurn) }) },
    facts.skipped.count > 0 && { label: say('Skipped posts'), value: say('{posts}', { posts: count(facts.skipped.count) }), skipped: true },
    facts.unsure > 0 && { label: say('Possibly a person'), value: say('{photos}', { photos: count(facts.unsure) }) },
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
const LOOK: readonly Run['situation'][] = ['other_login', 'page_language', 'restricted', 'profile_replaced', 'profile_private', 'profile_gone', 'page_changed', 'list_unread', 'posts_unread', 'gave_up', 'rate_limit_stopped', 'problem'];
const byHand = () => ({ label: say('Open the Instagram page yourself'), does: { type: 'open-instagram' } }) as const;
/** Where the owner finds what they have to change. */
const WHERE = inEachLanguage<Partial<Record<NonNullable<Run['situation']>, NonNullable<ScreenNotice['action']>>>>(() => ({
  no_folder: { label: say('Open Profiles'), does: 'profiles' },
  no_profiles: { label: say('Open Profiles'), does: 'profiles' },
  profile_off: { label: say('Open Profiles'), does: 'profiles' },
  server_moved: { label: say('Open Settings'), does: 'settings' },
  connection_refused: { label: say('Open Settings'), does: 'settings' },
  update_required: { label: say('Open Settings'), does: 'settings' },
}));
const toCaptions = () => ({ label: say('Open Captions'), does: 'captions' }) as const;

function notices(view: AppView, now: number): ScreenNotice[] {
  const { run, engine, mismatch } = view;
  const why = run.situation && situation(run.situation, run.until === undefined ? undefined : new Date(run.until));
  const trouble = situation(engine.trouble ?? 'server_lost');
  const away = engine.connection === 'problem' || engine.connection === 'unread' || (engine.connection === 'checking' && !!engine.trouble);
  const { doing, title: unserved } = situation(engine.captions?.halted || 'captions_no_server');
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
      action: { label: say('Check again'), does: { type: 'check-connection' } },
    },
    apart && { key: 'versions', tone: apart.tone, icon: 'triangle-alert', title: apart.title, words: `${apart.doing} ${apart.youCan ?? ''}` },
    engine.captions?.halted && !away && run.state !== 'needs_you' && { key: 'captions-halted', tone: 'warn', icon: engine.captions.halted === 'captions_not_started' ? 'triangle-alert' : 'server', title: unserved, words: doing, action: toCaptions() },
    // Told where a profile is chosen, before the work is begun.
    run.begins && !away && !engine.switching && { key: 'begins', tone: 'ok', icon: 'clock', title: say('If you start now, photos do not come right away'), words: beginNote(run, now) },
    engine.captions?.stuck &&
      !engine.captions.halted &&
      run.state !== 'needs_you' &&
      left > 0 && {
        key: 'captions',
        tone: 'warn',
        icon: 'sparkles',
        title: say('Captions continue later'),
        words: say('The computers that write captions cannot be reached now. Photos are still collected, and once a computer is back, the captions that are left are written by themselves: {count}.', { count: count(left) }),
        action: toCaptions(),
      },
    engine.forgetful && {
      key: 'forgetful',
      tone: 'warn',
      icon: 'hard-drive',
      title: say('The progress could not be noted on this computer'),
      words: say('The collected photos are safe. Check that there is free disk space.'),
    },
    run.closed &&
      !view.settings.autoResume && {
        key: 'closed',
        tone: 'warn',
        icon: 'clock',
        title: say('It stopped because the app was closed'),
        words: say('This computer is set not to continue by itself after a start. Press Continue to go on now.'),
        action: { label: say('Continue by itself from now on'), does: { type: 'auto-resume', on: true } },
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
            ? say('Sign in on the page below, and collecting continues by itself. If nothing happens after that, press ‘{button}’ above.', { button: mainAction(view)?.label ?? say('Continue') })
            : run.situation === 'check_screen'
              ? say('{doing} Finish it on the page below, and collecting continues by itself. If nothing happens, press Continue. If the page does not move on, open it yourself.', { doing: why.doing })
              : `${why.doing} ${why.youCan ?? ''}`,
        ...(run.state === 'needs_you' && (LOOK.includes(run.situation) || run.elsewhere?.opens) && !engine.byHand ? { action: byHand() } : {}),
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
const ELSEWHERE = inEachLanguage(() => ({ opens: say('Press the button to open it yourself, and it appears here'), stays: say('The app does not open this site') }));

/** Whether "Start now" is offered: while it waits for the beginning of its day, and where pressing it starts what stands still. At night it tells why nothing begins. */
function canBegin(view: AppView, now: number): boolean {
  const { run, speed } = view;
  if (!speed?.hours) return false;
  if (run.state === 'waiting') return run.situation === 'hours' && !run.day && !run.closing && canAskToBegin(speed.hours, now);
  return standsStill(run) && !!speed.hours.can_begin && mainAction(view)?.off === false;
}

/** Everything the collect screen shows at this time. */
export function collecting(view: AppView, now: number) {
  const { run, engine } = view;
  const { photos } = engine;
  const pause = run.pause && run.pause.until > now ? run.pause : undefined;
  const busy = run.state === 'working' || run.state === 'waiting';
  const started = busy || run.state === 'paused' || run.state === 'needs_you';
  const choice = engine.choices.find((c) => c.name === engine.selected);
  // A run over all profiles is at one of them.
  const who = started && run.profile ? profileLabel(run.profile, run.folder) : choice?.name ? profileLabel(choice.name, choice.folder) : everyone();
  const nothing = !engine.byHand && (engine.connection === 'needs_code' || (engine.choices.length < 2 && !started));
  const signIn = engine.instagram === 'needed';
  return {
    who,
    everyone: who === everyone(),
    face: engine.choices.find((c) => c.name && c.name === (started && run.profile ? run.profile : engine.selected))?.face,
    /** There is nobody to collect from yet. */
    nothing,
    signIn,
    pause,
    // After the work it stays as it ended, until something else is chosen.
    way: !nothing && !signIn && (started || (run.state === 'done' && Object.values(photos.counts).some((n) => n > 0))),
    writing: photos.now?.caption?.writing === true,
    title: nothing ? say('Get new photos') : title(view, who),
    lead: nothing ? say('It collects and saves only new photos of the profiles that are on.') : lead(view, now, pause, choice),
    notices: notices(view, now),
    rest: restOf(run, now),
    canStop: busy || ((run.state === 'paused' || run.state === 'needs_you') && !!engine.unfinished),
    // It sets only the owner's hours aside. With a day that is full, at night, or while they are open, nothing would come of it.
    canSkip: run.state === 'waiting' && run.situation === 'hours' && !run.day && !run.closing && !!view.speed?.hours && canSkipRest(view.speed.hours, now),
    canBegin: canBegin(view, now),
    bar: bar(view, now, pause),
    ribbon: ribbon(view, pause),
    facts: engine.facts && factsOf(run, engine.facts, now),
    page: run.elsewhere && !(engine.byHand === 'open' && run.elsewhere.opens) ? ELSEWHERE[run.elsewhere.opens ? 'opens' : 'stays'] : signIn ? say('You can click and type here yourself') : photos.now?.posted ? say('Post of {date}', { date: date(new Date(photos.now.posted)) }) : who,
    pageDoing: pageDoing(run, photos, !!pause),
  };
}

/** What happens in the page above this line, from the same news as the way of the photos. */
function pageDoing(run: Run, photos: PhotosView, pause: boolean) {
  if (run.state !== 'working' || run.step === 'stop') return undefined;
  if (pause) return say('Resting');
  if (run.step === 'prepare') return say('Getting ready');
  if (run.step === 'find') return say('Looking for posts');
  if (run.step === 'download' && photos.now?.step === 'downloading') return say('Downloading photo {number}', { number: photos.now.slide });
  if (run.step === 'open' || run.step === 'download') return say('Opening a post');
  return run.step && say('Checking the collected photos');
}

/** Before the page is there: what is waited for and how far that is. */
export function opening(run: Run, engine: EngineView, who: string): { words: string; state: 'done' | 'now' | undefined }[] {
  const asked = run.state === 'working' || run.state === 'waiting';
  const claimed = run.found !== undefined;
  const steps = [
    { words: say('Connected to the server'), done: engine.connection === 'connected' },
    { words: claimed ? say('Got the work from the server') : run.state === 'waiting' && run.situation ? situation(run.situation).title : say('Getting the work from the server'), done: claimed },
    { words: say('Opening the page of {who} on Instagram', { who }), done: false },
  ];
  const current = steps.findIndex((step) => !step.done);
  return steps.map(({ words, done }, index) => ({ words, state: done ? 'done' : asked && index === current ? 'now' : undefined }));
}

/** What is worth knowing about a profile beside its name. */
function lately(choice: Choice): string {
  if (choice.stopped) return choice.reached?.total ? say('Posts collected: {done}/{all}', { done: count(choice.reached.done), all: count(choice.reached.total) }) : say('Continues where it stopped');
  if (choice.last) return say('{ago}, saved {photos}', { ago: ago(new Date(choice.last.at)), photos: count(choice.last.saved) });
  if (choice.lastCheck !== undefined) return say('checked {ago}', { ago: ago(new Date(choice.lastCheck)) });
  return choice.photos ? say('{photos} saved', { photos: count(choice.photos) }) : say('First collection');
}

/** The profiles to choose from, those that wait for something first. */
export function offered({ choices }: EngineView) {
  const { stopped, left, received } = byStanding(choices);
  const row = (section?: string) => (c: Choice) => ({
    id: c.name,
    label: c.name ? profileLabel(c.name, c.folder) : everyone(),
    group: !c.name,
    note: c.name || c.stopped ? lately(c) : say('{profiles}', { profiles: count(choices.length - 1) }),
    avatar: c.face,
    section,
  });
  return [
    ...choices.filter((c) => !c.name).map(row()),
    ...stopped.map(row(say('Stopped halfway: {profiles}', { profiles: count(stopped.length) }))),
    ...left.map(row(say('To collect: {profiles}', { profiles: count(left.length) }))),
    ...received.map(row(say('Collected: {profiles}', { profiles: count(received.length) }))),
  ];
}
