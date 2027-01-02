// What the owner reads of the limits and the hours of collecting, in the app and on the server.
// The numbers are the server's.
import type { HoursState, SpeedState } from '../../../server/generated/web-v1';
import { count, dayAndTime } from './format';
import { inEachLanguage } from './language';
import { say } from './say';

/** What an earlier server does not tell is left out. */
export type Pace = Pick<SpeedState, 'speed' | 'lowered' | 'counted' | 'developing'> & { offers: readonly SpeedState['offers'][number][]; hours?: HoursState };

/** How many posts a day, from the most careful one on. */
export const SPEEDS = inEachLanguage(
  () =>
    [
      { value: 'slow', label: say('Careful') },
      { value: 'normal', label: say('Medium') },
      { value: 'fast', label: say('Aggressive') },
    ] as const,
);
const spell = (minutes: number) => [minutes >= 60 ? say('{hours} hr', { hours: Math.floor(minutes / 60) }) : '', minutes % 60 ? say('{minutes} min', { minutes: minutes % 60 }) : ''].filter(Boolean).join(' ');
/** What the chosen speed means. The numbers are the server's. */
export function speedNote({ speed, offers, hours, lowered, developing }: Pace): string {
  const offer = offers.find((o) => o.speed === speed);
  // Developer mode tells of itself.
  const free = developing ? undefined : hours?.day_free_until;
  const told: string[] = [];
  if (offer) {
    const most = count(offer.posts_a_day);
    const spent = spell(offer.minutes_for_100_posts);
    told.push(
      free
        ? say('About {spent} for 100 posts. No daily limit until {until}, and at most {most} posts a day after that. The daily limit still counts while requests are refused or slowed down.', { spent, most, until: dayAndTime(new Date(free)) })
        : say('About {spent} for 100 posts, at most {most} posts a day.', { most, spent }),
    );
  }
  if (lowered) {
    const most = count(lowered.posts_a_day);
    told.push(
      lowered.refused
        ? say('For now it is at most {most} posts a day, because Instagram refused requests. That doubles after every 7 days of collecting without trouble, and is back to normal after about 14 days at most.', { most })
        : say('For now it is at most {most} posts a day, because Instagram became slow. That goes back to normal within a few hours without trouble.', { most }),
    );
  }
  if (speed === 'fast') told.push(say('Instagram is more likely to refuse requests for a while.'));
  return told.join(' ');
}
/** Until when developer mode goes on, and what still holds. Nothing while it is off or over. */
export function developingNote({ developing }: Pick<Pace, 'developing'>, now = Date.now()): string | undefined {
  if (!developing || !(Date.parse(developing.until) > now)) return undefined;
  return say('On until {until}: no chosen hours, daily limit or rests, but nothing from 22:00 to 08:00. At most {most} posts an hour for all computers together, and refused requests end it.', {
    until: dayAndTime(new Date(developing.until)),
    most: count(developing.posts_an_hour),
  });
}
/** What fills the limit of a day now. */
export function countedNote({ posts, lists, most_posts, since }: NonNullable<Pace['counted']>): string {
  const values = { posts: count(posts), lists: count(lists), most: count(most_posts) };
  return since
    ? say('Counted since {since}: posts {posts}, lists {lists}. Up to {most} posts are opened in the current hours.', { ...values, since: dayAndTime(new Date(since)) })
    : say('Counted in the last 24 hours: posts {posts}, lists {lists}. Up to {most} posts are opened in the current hours.', { ...values });
}

/** How the time zone of the server is called. One from before 0.00.57 does not tell it. */
export const zoneName = (zone?: string | null) => (!zone || zone === 'Asia/Seoul' ? say('Korean time') : say('{zone} time', { zone }));

const twoDigits = (n: number) => String(n).padStart(2, '0');
type Windows = HoursState['windows'];
/** Minutes since midnight. Nothing is collected at night, whatever the owner chose: see `core/base/hours.rs`. */
export const BY_DAY = { from: 8 * 60, to: 22 * 60 } as const;
export const isWholeDay = (windows: Windows) => windows.length === 1 && windows[0]!.from === BY_DAY.from && windows[0]!.to === BY_DAY.to;
/** What the server makes of a choice: without the night, and the whole day where nothing else is left. */
export function byDay({ on, windows }: Pick<HoursState, 'on' | 'windows'>): Windows {
  const day = windows.map(({ from, to }) => ({ from: Math.max(from, BY_DAY.from), to: Math.min(to, BY_DAY.to) })).filter(({ from, to }) => from < to);
  return on && day.length ? day : [BY_DAY];
}
/** The minute of the day where the server is. */
function minuteOf(now: number, zone?: string | null): number {
  const shown = new Intl.DateTimeFormat('en-GB', { timeZone: zone || 'Asia/Seoul', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(now);
  const [hour = 0, minute = 0] = shown.split(':').map(Number);
  return hour * 60 + minute;
}
/** Whether collecting is over for these hours before `until`, or is over already. */
export function closesBefore(hours: HoursState | undefined, now: number, until: number): boolean {
  const at = minuteOf(now, hours?.zone);
  const day = hours?.windows && !hours.free_until ? byDay(hours) : [BY_DAY];
  const open = day.find(({ from, to }) => at >= from && at < to);
  return !open || until - now >= (open.to - at) * 60_000;
}
/** From then on every computer has begun its day, each at a time of its own. */
const ALL_BEGAN = 10 * 60;
/** Whether the rest now is one of the owner's own hours, and not the night or a day that this computer did not begin yet. */
export function canSkipRest({ windows, zone, free_until }: HoursState, now: number): boolean {
  if (free_until || isWholeDay(windows)) return false;
  const at = minuteOf(now, zone);
  return at >= ALL_BEGAN && at < BY_DAY.to;
}
/** Whether the owner may ask this computer to begin its day now. At night too, and then it is told why nothing begins. */
export const canAskToBegin = (hours: HoursState, now: number) => !!hours.can_begin || isNight(hours, now);
export function isNight({ zone }: Pick<HoursState, 'zone'>, now: number): boolean {
  const at = minuteOf(now, zone);
  return at < BY_DAY.from || at >= BY_DAY.to;
}
/** What the button that begins the day does, and what it leaves. */
export const beginTitle = () => say('Begin collecting now, and not at its own time. Only today. The daily limit and every rest stay the same.');
/** `10:00~13:00, 17:00~22:00`, until when they do not count, and when this computer goes on. With `all` it is told of every computer. */
export function hoursNote({ on, windows, free_until, zone, opens_at }: HoursState, all = false): string {
  const clock = (minutes: number) => `${twoDigits(Math.floor(minutes / 60))}:${twoDigits(minutes % 60)}`;
  const day = byDay({ on, windows });
  const times = day.map(({ from, to }) => `${clock(from)}~${clock(to)}`).join(', ');
  const told = [say('Photos are collected only at {times} ({zone}).', { times, zone: zoneName(zone) })];
  if (free_until) told.push(say('Until {until} these hours are set aside, and photos are collected from 08:00 to 22:00.', { until: dayAndTime(new Date(free_until)) }));
  // Hours that begin later, or end before all have begun, have no such span.
  const first = free_until ? BY_DAY : day[0]!;
  if (all) {
    if (first.from < ALL_BEGAN && first.to >= ALL_BEGAN) told.push(say('Each computer begins its day at a time of its own between {from} and 10:00.', { from: clock(first.from) }));
  } else if (opens_at) told.push(say('It is resting time now, and this computer begins again on {when}.', { when: dayAndTime(new Date(opens_at)) }));
  return told.join(' ');
}
/** What a field for a date and time holds, by the clock of this computer. */
export function writtenTime(text: string): number | undefined {
  const time = /^\d{4}-\d\d-\d\dT\d\d:\d\d$/.test(text) ? Date.parse(text) : NaN;
  return Number.isFinite(time) ? time : undefined;
}
