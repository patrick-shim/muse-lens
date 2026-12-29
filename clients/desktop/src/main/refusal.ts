/** What the owner sees of a refusal by Instagram, and of the waits that follow from it. */
import { forOwner } from '../host/instagram';
import type { HostState } from '../host/types';
import type { AppView, Run } from '../shared/view';

const DAY = 86_400_000;
/** The slower pace that a refusal leaves is over after this long at the latest. */
const FELT = 8 * DAY;
const BLOCKED: readonly Run['situation'][] = ['too_many_requests', 'pace_day_lowered', 'rate_limit_stopped', 'gave_up'];

const SOON = 5 * 60_000;

type Shown = Pick<AppView, 'run' | 'speed'>;

/** The posts of the last 24 hours, if they are as many as a day may have. Of several logins the app does not know its own. */
export function dayFull(speed: Omit<NonNullable<AppView['speed']>, 'busy'> | undefined, now = Date.now()): Run['day'] {
  const most = speed?.lowered?.posts_a_day ?? speed?.offers?.find((one) => one.speed === speed.speed)?.posts_a_day;
  const opened = speed?.used?.length === 1 ? speed.used[0]!.last_24_hours.posts : undefined;
  if (most === undefined || opened === undefined || opened < most || !(Date.parse(speed?.posts_from ?? '') > now)) return undefined;
  // The owner may set the day aside, but not what is left of it after a refusal.
  return speed?.hours?.day_free_until && !speed.lowered ? undefined : { opened, most };
}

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
  // The hours of rest do not hide that Instagram also refused.
  if (!refused || age > FELT || !(BLOCKED.includes(run.situation) || (run.situation === 'hours' && felt) || run.pause?.situation === 'too_many_requests')) return;
  const { at, source, said, retryAfterAt } = refused;
  run.refusal = { at, source, ...(['pace_day_lowered', 'hours'].includes(run.situation ?? '') ? { over: true } : {}), ...(said ? { said } : {}), ...(retryAfterAt ? { retryAfter: retryAfterAt } : {}) };
}
