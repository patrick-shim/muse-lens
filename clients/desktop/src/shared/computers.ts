// What each connected computer does, in the words of the screen and of `muselens app computers`:
// of this one as it is now, and of the others as the server knows it.
import type { ComputerNow, ComputerOrder, ComputerSaid, ComputerStands, ComputerWork, SaidWork, WaitReason } from '../../../../server/generated/web-v1';
import { WAITS } from '../../../../ui/src/words/situations';
import { otherName, plainName } from '../../../../ui/src/words/computer-names';
import { date, dayAndTime, shortDate, until } from '../../../../ui/src/words/format';
import { isOrder, orderWaits } from '../../../../ui/src/words/orders';
import { mainAction } from './presentation';
import type { AppView, ComputerView, Run } from './view';
import { say } from './words/say';

type Standing = Pick<ComputerView, 'state' | 'words'>;

const idle = (): Standing => ({ state: 'idle', words: say('Nothing to collect') });
const rests = () => say('Resting');
/** `쉬는 중 · 17:00까지`. It says when the rest is over, and not that anything goes on then: the owner may have stopped it. */
const resting = (end: number | undefined, now: number): Standing => ({
  state: 'resting',
  words: end !== undefined && end > now ? say('{resting} · until {when}', { resting: rests(), when: until(new Date(end), new Date(now)) }) : rests(),
});

/** `오늘 08:12`, `어제 23:40`, `1월 3일 07:20`. */
function lastSeen(at: number, now: number) {
  const [when, today] = [new Date(at), new Date(now)];
  const time = dayAndTime(when).split(' ').at(-1);
  const days = [0, 1].map((back) => date(new Date(today.getFullYear(), today.getMonth(), today.getDate() - back)));
  if (days.includes(date(when))) return `${shortDate(when, today)} ${time}`;
  return when.getFullYear() === today.getFullYear() ? dayAndTime(when) : `${date(when)} ${time}`;
}

/** How work stands that the server knows and that does not go on. One from a newer server only stands still. */
const STANDS: Partial<Record<WaitReason, ComputerView['state']>> = {
  archive_unavailable: 'resting',
  signed_out: 'needs_you',
  restricted: 'needs_you',
  paused: 'stopped',
  profile_off: 'stopped',
  saving: 'saving',
  computer_not_answering: 'unknown',
};
/** A stop puts the work back among what waits for a computer, so these say no more than that. */
const stopped = (): Standing => ({ state: 'stopped', words: say('Stopped') });

const time = (text: string | null | undefined) => (text ? Date.parse(text) : undefined);

/** What the server says of one that has work. */
function byServer({ reason, until: end }: ComputerWork, waiting: ComputerNow['waiting'], now: number): Standing {
  const rest = waiting && waiting.reason !== 'stopped' ? resting(time(waiting.until), now) : undefined;
  if (!reason) return waiting ? (rest ?? { state: 'needs_you', words: say('Needs you') }) : { state: 'working', words: say('Collecting now') };
  if (reason === 'rate_limited') return resting(time(end) ?? time(waiting?.until), now);
  const state = STANDS[reason];
  return state ? { state, words: WAITS[reason].open.label } : (rest ?? stopped());
}

/** What this app knows of itself. Nothing while it has no work of its own. */
function byItself(run: Run, now: number): Standing | undefined {
  switch (run.state) {
    case 'working':
      if (run.step === 'stop') return { state: 'working', words: say('Stopping') };
      return run.pause ? resting(run.pause.until, now) : { state: 'working', words: say('Collecting now') };
    case 'waiting':
      return run.until === undefined ? { state: 'resting', words: say('Waiting') } : resting(run.until, now);
    case 'paused':
      return run.closed ? stopped() : { state: 'stopped', words: say('Paused') };
    case 'needs_you':
      return { state: 'needs_you', words: run.situation === 'sign_in' ? say('Sign in needed') : say('Needs you') };
    default:
      return undefined;
  }
}

const SAYS: Readonly<Record<ComputerView['state'], ComputerStands | undefined>> = {
  working: 'working', resting: 'resting', stopped: 'stopped', needs_you: 'needs_you', idle: 'idle', saving: undefined, away: undefined, unknown: undefined,
};
const isStanding = (state: string): state is ComputerView['state'] => Object.hasOwn(SAYS, state);

/** Its work with the numbers of its own screen. */
function inHand({ profile, postsDone, postsTotal }: Run): SaidWork | undefined {
  if (!profile) return undefined;
  return { username: profile, ...(postsTotal ? { post: Math.min(postsDone, postsTotal), posts: postsTotal } : {}) };
}

/** How this computer stands, for the server and the other computers. Work that needs somebody here is not taken up from there. */
export function ownState(view: AppView, now = Date.now()): ComputerSaid {
  const { update, run } = view;
  const main = mainAction(view);
  const offered = main && !main.off ? main.command.type : undefined;
  const takes: ComputerOrder[] = [];
  if (offered === 'pause' || (offered === 'resume' && run.state === 'paused')) takes.push(offered);
  if (update?.now) takes.push('update');
  const itself = byItself(run, now);
  const work = itself && inHand(run);
  const { state, words } = itself ?? idle();
  const says = update?.state === 'installing' ? ({ stands: 'resting', words: say('Changing to a new version'), takes: [] } as const) : { stands: SAYS[state] ?? 'idle', words, takes };
  return { ...says, takes: [...says.takes], ...(work ? { work } : {}) };
}

/** What another one says of itself. One from a newer app may stand in a way that is not known here. */
const bySaying = ({ stands, words }: ComputerSaid): Standing => ({ state: isStanding(stands) ? stands : 'unknown', words });

/** What another one has in hand. The numbers that its own screen shows come before those that the server recorded. */
function goesOn(said: SaidWork | null | undefined, recorded: ComputerNow['work']) {
  const work = said ?? recorded;
  if (!work) return undefined;
  const same = recorded?.username === work.username ? recorded : undefined;
  const far = work.posts ? work : same;
  return { profile: work.username, folder: same?.folder, done: far?.post ?? undefined, total: far?.posts ?? undefined };
}

export type Asked = {
  computers: readonly ComputerNow[];
  /** The answer is old: the server gives none, or it is asked again just now. */
  old?: 'no_answer' | 'asking' | undefined;
};

/** Nothing is asked of this one or of one that nobody knows about now. */
function orders({ own, said, ordered }: ComputerNow, old: Asked['old']): Pick<ComputerView, 'takes' | 'ordered'> {
  if (old || own) return {};
  const takes = orderWaits(ordered) ? [] : (said?.takes ?? []).filter(isOrder);
  return { ...(takes.length ? { takes } : {}), ...(ordered && isOrder(ordered.order) ? { ordered } : {}) };
}

/** Each computer, this one first and the others by their names. */
export function computersView({ computers, old }: Asked, run: Run, faces: Readonly<Record<string, string>> = {}, now = Date.now()): ComputerView[] {
  const views = computers.map((one): ComputerView => {
    const seen = time(one.last_seen);
    const plain = { id: one.id, own: one.own, name: one.own ? plainName(one.name) : otherName(one.name), ...(seen === undefined ? {} : { seen }), ...orders(one, old) };
    const shown = ({ state, words }: Standing, work?: { profile: string; folder?: string | undefined; done?: number | undefined; total?: number | undefined }): ComputerView => {
      if (!work) return { ...plain, state, words };
      const { profile, folder, done, total } = work;
      const face = faces[profile];
      return {
        ...plain, state, words, profile,
        ...(folder === undefined ? {} : { folder }), ...(face === undefined ? {} : { face }),
        ...(done === undefined ? {} : { done }), ...(total ? { total } : {}),
      };
    };
    const itself = one.own ? byItself(run, now) : undefined;
    if (itself) return shown(itself, run.profile ? { profile: run.profile, folder: run.folder, done: run.postsDone, total: run.postsTotal } : undefined);
    if (old && !one.own) return shown({ state: 'unknown', words: old === 'asking' ? say('Checking') : say('Unknown, the server does not answer') });
    const { work, said, ordered } = one;
    if (!one.own && said) {
      const says = bySaying(said);
      const waits = orderWaits(ordered);
      const goes = says.state === 'idle' ? undefined : goesOn(said.work, work);
      return shown(waits ? { ...says, words: waits } : says, goes);
    }
    if (!one.own && !one.online) return shown({ state: 'away', words: seen === undefined ? say('Switched off') : say('Off since {when}', { when: lastSeen(seen, now) }) });
    // The server hears a little later that the work here has ended.
    if (!work || (one.own && (old || !work.reason))) return shown(idle());
    return shown(byServer(work, one.waiting, now), { profile: work.username, folder: work.folder, done: work.post ?? undefined, total: work.posts ?? undefined });
  });
  return views.sort((a, b) => Number(b.own) - Number(a.own) || a.name.localeCompare(b.name, 'ko'));
}

/** So many fit beside each other. */
const BESIDE = 3;
/** The ones for the row on the screen, in their order. Of too many, those that were closed longest ago are left out. One alone has nobody beside it. */
export function besideEachOther(computers: readonly ComputerView[] = []): readonly ComputerView[] {
  if (computers.length < 2) return [];
  const rank = (one: ComputerView) => (one.own ? 0 : one.state === 'away' ? 2 : 1);
  const kept = new Set([...computers].sort((a, b) => rank(a) - rank(b) || (b.seen ?? 0) - (a.seen ?? 0)).slice(0, BESIDE));
  return computers.filter((one) => kept.has(one));
}
