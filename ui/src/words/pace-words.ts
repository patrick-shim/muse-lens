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
  return say('On until {until}: no collecting hours, daily limit or rests. At most {most} posts an hour for all computers together, and refused requests end it.', {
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
/** `10:00~13:00, 17:00~22:00`, and until when they do not count. */
export function hoursNote({ on, windows, free_until, zone }: HoursState): string {
  if (!on) return say('Photos are collected at any time.');
  const clock = (minutes: number) => `${twoDigits(Math.floor(minutes / 60))}:${twoDigits(minutes % 60)}`;
  const times = windows.map(({ from, to }) => `${clock(from)}~${clock(to)}`).join(', ');
  const shown = say('Photos are collected only at {times} ({zone}).', { times, zone: zoneName(zone) });
  if (!free_until) return shown;
  return `${shown} ${say('No rest until {until}.', { until: dayAndTime(new Date(free_until)) })}`;
}
/** What a field for a date and time holds, by the clock of this computer. */
export function writtenTime(text: string): number | undefined {
  const time = /^\d{4}-\d\d-\d\dT\d\d:\d\d$/.test(text) ? Date.parse(text) : NaN;
  return Number.isFinite(time) ? time : undefined;
}
