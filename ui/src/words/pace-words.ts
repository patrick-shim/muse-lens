// What the owner reads of the limits and the hours of collecting, in the app and on the server.
// The numbers are the server's.
import type { HoursState, SpeedState } from '../../../server/generated/web-v1';
import { count } from './format';

/** What an earlier server does not tell is left out. */
export type Pace = Pick<SpeedState, 'speed' | 'lowered' | 'counted'> & { offers: readonly SpeedState['offers'][number][]; hours?: HoursState };

/** How many posts a day, from the most careful one on. */
export const SPEEDS = [
  { value: 'slow', label: '보수' },
  { value: 'normal', label: '중간' },
  { value: 'fast', label: '공격적' },
] as const;
const spell = (minutes: number) => [minutes >= 60 ? `${Math.floor(minutes / 60)}시간` : '', minutes % 60 ? `${minutes % 60}분` : ''].filter(Boolean).join(' ');
/** What the chosen speed means. The numbers are the server's. */
export function speedNote({ speed, offers, hours, lowered }: Pace): string {
  const offer = offers.find((o) => o.speed === speed);
  const most = offer && `하루 최대 ${count(offer.posts_a_day)}개`;
  const free = hours?.day_free_until;
  const day = free ? `${koreanDay(free)}까지는 하루 한도가 없고 그 뒤에는 ${most}입니다. 요청이 막혔거나 느려진 동안에는 하루 한도를 지킵니다.` : `${most}입니다.`;
  const time = offer ? `포스트 100개에 약 ${spell(offer.minutes_for_100_posts)}, ${day}` : '';
  const now = lowered ? ` 지금은 ${lowered.refused ? '인스타그램이 요청을 막아' : '인스타그램이 느려져'} 하루 최대 ${count(lowered.posts_a_day)}개로 줄여 받습니다. ${lowered.refused ? '문제없이 수집한 날이 7일 쌓일 때마다 두 배로 늘고, 길면 14일쯤 뒤에 원래대로 돌아옵니다.' : '문제없이 받으면 몇 시간에 걸쳐 돌아옵니다.'}` : '';
  return `${time}${now}${speed === 'fast' ? ' 인스타그램이 요청을 잠시 막을 가능성이 더 큽니다.' : ''}`.trim();
}
/** What fills the limit of a day now. */
export function countedNote({ posts, lists, most_posts, since }: NonNullable<Pace['counted']>): string {
  return `${since ? `${koreanDay(since)}부터 다시 세어` : '최근 24시간에'} 포스트 ${count(posts)}개, 목록 ${count(lists)}번을 셌습니다. 지금 받는 시간에는 포스트 ${count(most_posts)}개까지 엽니다.`;
}

const twoDigits = (n: number) => String(n).padStart(2, '0');
/** `10:00~13:00, 17:00~22:00`, and until when they do not count. */
export function hoursNote({ on, windows, free_until }: HoursState): string {
  if (!on) return '시간과 상관없이 받습니다.';
  const clock = (minutes: number) => `${twoDigits(Math.floor(minutes / 60))}:${twoDigits(minutes % 60)}`;
  const shown = `${windows.map(({ from, to }) => `${clock(from)}~${clock(to)}`).join(', ')}에만 받습니다 (한국 시간).`;
  if (!free_until) return shown;
  return `${shown} ${koreanDay(free_until)}까지는 쉬지 않습니다.`;
}
const KOREA = 9 * 3_600_000;
export function koreanDate(time: string) {
  const day = new Date(Date.parse(time) + KOREA);
  return `${day.getUTCMonth() + 1}월 ${day.getUTCDate()}일`;
}
function koreanDay(time: string) {
  const until = new Date(Date.parse(time) + KOREA);
  return `${koreanDate(time)} ${twoDigits(until.getUTCHours())}:${twoDigits(until.getUTCMinutes())}`;
}
/** What a field for a date and time holds, read as a time in Korea. */
export function koreanTime(text: string): number | undefined {
  const time = /^\d{4}-\d\d-\d\dT\d\d:\d\d$/.test(text) ? Date.parse(`${text}:00Z`) - KOREA : NaN;
  return Number.isFinite(time) ? time : undefined;
}
