import type { AppView, Run } from '../../shared/view';

/** The posts of the last 24 hours, if they are as many as a day may have. Of several logins the app does not know its own. */
export function dayFull(speed: Omit<NonNullable<AppView['speed']>, 'busy'> | undefined, now = Date.now()): Run['day'] {
  // Then only the limit of an hour can make the posts wait.
  if (speed?.developing) return undefined;
  // The server says that the posts wait for the hours, as they do every night, also after a day that was full.
  if (speed?.posts_limit === 'hours') return undefined;
  const most = speed?.lowered?.posts_a_day ?? speed?.offers?.find((one) => one.speed === speed.speed)?.posts_a_day;
  const opened = speed?.used?.length === 1 ? (speed.counted?.posts ?? speed.used[0]!.last_24_hours.posts) : undefined;
  if (most === undefined || opened === undefined || opened < most || !(Date.parse(speed?.posts_from ?? '') > now)) return undefined;
  // The owner may set the day aside, but not what is left of it after a refusal.
  return speed?.hours?.day_free_until && !speed.lowered ? undefined : { opened, most };
}
