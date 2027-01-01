/** What the owner sees of a refusal by Instagram, and of the waits that follow from it. */
import { forOwner } from '../../host/instagram/instagram';
import type { HostState } from '../../host/base/types';
import type { AppView, Run } from '../../shared/view';
import { closesBefore } from '../../shared/presentation';
import { dayFull, dayHasRoom } from '../server/day-full';

const DAY = 86_400_000;
/** The slower pace that a refusal leaves is over after this long at the latest. */
const FELT = 8 * DAY;
const BLOCKED: readonly Run['situation'][] = ['too_many_requests', 'pace_day_lowered', 'rate_limit_stopped', 'gave_up'];

/** What a wait may be told as while the account is refused, though that is the reason. */
const HIDES: readonly Run['situation'][] = ['too_many_requests', 'pace', 'pace_day', 'pace_day_lowered'];

const SOON = 5 * 60_000;

type Shown = Pick<AppView, 'run' | 'speed'>;

/**
 * The server names one reason for the hours of rest and for a limit. It is the one that the
 * photos wait for longest: a limit that lasts longer than the hours is still the limit, also
 * when the list goes on before.
 */
export function showHours({ run, speed }: Shown, state: HostState, now = Date.now()): void {
  if (run.state !== 'waiting' || run.until === undefined || state.run.waitReason !== 'pace_limit') return;
  const day = dayFull(speed, now);
  if (day) run.day = day;
  const opens = Date.parse(speed?.hours?.opens_at ?? '');
  const posts = Date.parse(speed?.posts_from ?? '');
  if (day && posts > run.until + SOON) run.situation = 'pace_day';
  else if (opens > now && run.until < opens + SOON) run.situation = 'hours';
  // Until now it was guessed from the time left, which in the last hour looks like a short limit.
  else if (day && posts > run.until - SOON) run.situation = 'pace_day';
  // The next post is due only after the hours that are open now.
  else if (speed?.posts_limit === 'hours' && Math.abs(posts - run.until) < SOON) {
    run.situation = 'hours';
    run.closing = true;
  }
  // It was guessed from the time left, and the day is not full. A list that is too long for what is
  // left of this evening waits like that for the next hours, and sometimes for other lists.
  else if (run.situation === 'pace_day' && dayHasRoom(speed)) {
    run.situation = closesBefore(speed?.hours, now, run.until) ? 'hours' : 'pace';
    if (run.situation === 'hours') run.closing = true;
  }
}

/** What a start would come to now. Before it, so that the owner need not find out. Until `rests` the account asks for nothing. */
export function showBegins({ run, speed }: Shown, rests = 0, now = Date.now()): void {
  if (!['idle', 'done', 'paused'].includes(run.state)) return;
  const posts = Date.parse(speed?.posts_from ?? '');
  if (!(posts > now + SOON)) return;
  const day = dayFull(speed, now);
  // Stopped during a rest, the screen says already how long it goes on.
  if (run.restsUntil !== undefined && !day) return;
  const opens = Date.parse(speed?.hours?.opens_at ?? '');
  const lists = Math.max(opens > now ? opens : 0, rests > now ? rests : 0);
  run.begins = { postsFrom: Math.max(posts, rests), ...(lists ? { listsFrom: Math.min(lists, Math.max(posts, rests)) } : {}), ...(rests > now ? { rests: true } : {}) };
  if (day) run.day = day;
}

/** Instagram sent the page to another site for its question. The page itself stayed as it was. */
export function showElsewhere({ run, engine }: Pick<AppView, 'run' | 'engine'>, { browser }: Pick<HostState, 'browser'>): void {
  const site = browser.elsewhere;
  if (site && (run.situation === 'check_screen' || run.situation === 'sign_in' || engine.byHand)) run.elsewhere = { site, opens: forOwner(`https://${site}/`) };
}

/** What goes on at the end of a wait, when that is only the list of the posts. */
export function showLists({ run, speed }: Shown, state: HostState): void {
  if (run.state !== 'waiting' || run.until === undefined || !state.run.waitReason?.startsWith('pace_')) return;
  const from = Date.parse(speed?.posts_from ?? '');
  if (from > run.until + SOON) run.lists = { postsFrom: from };
  else if (state.run.progress?.phase === 'discovery') run.lists = {};
}

export function showRefusal({ run, speed }: Shown, refused: HostState['refused'], now = Date.now()): void {
  const age = refused ? now - refused.at : Infinity;
  // The server knows it of every computer. An earlier one does not tell, but for a day after a
  // refusal of this computer its limits are lower for sure.
  const felt = speed?.lowered?.refused || (refused?.source === 'page' && age < DAY);
  if (run.situation === 'pace_day' && felt) run.situation = 'pace_day_lowered';
  // One refusal makes all computers wait. Only the refused one knows what it was answered.
  if (run.state === 'waiting' && Date.parse(speed?.refused_until ?? '') > now && HIDES.includes(run.situation))
    run.situation = refused && (age < DAY || (refused.retryAfterAt ?? 0) > now) ? 'too_many_requests' : 'refused_elsewhere';
  // The hours of rest do not hide that Instagram also refused.
  if (!refused || age > FELT || !(BLOCKED.includes(run.situation) || (run.situation === 'hours' && felt) || run.pause?.situation === 'too_many_requests')) return;
  const { at, source, said, retryAfterAt } = refused;
  run.refusal = { at, source, ...(['pace_day_lowered', 'hours'].includes(run.situation ?? '') ? { over: true } : {}), ...(said ? { said } : {}), ...(retryAfterAt ? { retryAfter: retryAfterAt } : {}) };
}
