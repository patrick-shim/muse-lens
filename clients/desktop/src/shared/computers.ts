// What each connected computer does, in the words of the screen and of `muselens app computers`:
// of this one as it is now, and of the others as the server knows it.
import type { ComputerNow, ComputerWork, WaitReason } from '../../../../server/generated/web-v1';
import { WAITS } from '../../../../server/generated/situations';
import { otherName, plainName } from '../../../../ui/src/words/computer-names';
import { dayAndTime, shortDate, until } from '../../../../ui/src/words/format';
import type { ComputerView, Run } from './view';

type Standing = Pick<ComputerView, 'state' | 'words'>;

const IDLE: Standing = { state: 'idle', words: '받는 일이 없습니다' };
const RESTS = '쉬는 중';
/** `쉬는 중 · 17:00까지`. It says when the rest is over, and not that anything goes on then: the owner may have stopped it. */
const resting = (end: number | undefined, now: number): Standing => ({
  state: 'resting',
  words: end !== undefined && end > now ? `${RESTS} · ${until(new Date(end), new Date(now))}까지` : RESTS,
});

/** `오늘 08:12`, `어제 23:40`, `1월 3일 07:20`. */
function lastSeen(at: number, now: number) {
  const when = new Date(at);
  const day = shortDate(when, new Date(now));
  return /^\D/.test(day) ? `${day} ${dayAndTime(when).split(' ').at(-1)}` : dayAndTime(when);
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
const STOPPED: Standing = { state: 'stopped', words: '멈춤' };

const time = (text: string | null | undefined) => (text ? Date.parse(text) : undefined);

/** What the server says of one that has work. */
function byServer({ reason, until: end }: ComputerWork, waiting: ComputerNow['waiting'], now: number): Standing {
  const rest = waiting && waiting.reason !== 'stopped' ? resting(time(waiting.until), now) : undefined;
  if (!reason) return waiting ? (rest ?? { state: 'needs_you', words: '확인 필요' }) : { state: 'working', words: '받는 중' };
  if (reason === 'rate_limited') return resting(time(end) ?? time(waiting?.until), now);
  const state = STANDS[reason];
  return state ? { state, words: WAITS[reason].open.label } : (rest ?? STOPPED);
}

/** What this app knows of itself. Nothing while it has no work of its own. */
function byItself(run: Run, now: number): Standing | undefined {
  switch (run.state) {
    case 'working':
      if (run.step === 'stop') return { state: 'working', words: '멈추는 중' };
      return run.pause ? resting(run.pause.until, now) : { state: 'working', words: '받는 중' };
    case 'waiting':
      return run.until === undefined ? { state: 'resting', words: '기다리는 중' } : resting(run.until, now);
    case 'paused':
      return { state: 'stopped', words: '일시정지' };
    case 'needs_you':
      return { state: 'needs_you', words: run.situation === 'sign_in' ? '로그인 필요' : '확인 필요' };
    default:
      return undefined;
  }
}

export type Asked = {
  computers: readonly ComputerNow[];
  /** The answer is old: the server gives none, or it is asked again just now. */
  old?: 'no_answer' | 'asking' | undefined;
};

/** Each computer, this one first and the others by their names. */
export function computersView({ computers, old }: Asked, run: Run, faces: Readonly<Record<string, string>> = {}, now = Date.now()): ComputerView[] {
  const views = computers.map((one): ComputerView => {
    const seen = time(one.last_seen);
    const plain = { id: one.id, own: one.own, name: one.own ? plainName(one.name) : otherName(one.name), ...(seen === undefined ? {} : { seen }) };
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
    if (old && !one.own) return shown({ state: 'unknown', words: old === 'asking' ? '확인하는 중' : '서버가 답하지 않아 모름' });
    if (!one.own && !one.online) return shown({ state: 'away', words: seen === undefined ? '꺼져 있음' : `${lastSeen(seen, now)}부터 꺼짐` });
    const { work } = one;
    // The server hears a little later that the work here has ended.
    if (!work || (one.own && (old || !work.reason))) return shown(IDLE);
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
