// Numbers and times as the screens say them. Times arrive in UTC and are shown local.
const numbers = new Intl.NumberFormat('ko-KR');

export const count = (value: number) => numbers.format(value);

export const secondsPerPhoto = (seconds: number) =>
  `한 장에 ${numbers.format(Math.round(seconds * 10) / 10)}초`;

/** The name of a profile everywhere: the account, and the folder it is saved in. */
export const profileLabel = (name: string, folder?: string | null) =>
  folder && folder !== name ? `${name} (${folder})` : name;

/** How long something still takes: `12초`, `3분`, `1시간 5분`. */
export function lasting(seconds: number) {
  const whole = Math.max(0, Math.round(seconds));
  if (whole < 60) return `${whole}초`;
  const minutes = Math.round(whole / 60);
  if (minutes < 60) return `${minutes}분`;
  return minutes % 60 ? `${Math.floor(minutes / 60)}시간 ${minutes % 60}분` : `${minutes / 60}시간`;
}

/** The same as a clock that runs down: `4:26`, `4:59:12`. */
export function countdown(seconds: number) {
  const whole = Math.max(0, Math.ceil(seconds));
  const [hours, minutes] = [Math.floor(whole / 3600), Math.floor(whole / 60) % 60];
  return `${hours ? `${hours}:${two(minutes)}` : minutes}:${two(whole % 60)}`;
}

const day = (date: Date) => Date.UTC(date.getFullYear(), date.getMonth(), date.getDate());
const daysBetween = (from: Date, to: Date) => Math.round((day(to) - day(from)) / 86_400_000);
const two = (value: number) => String(value).padStart(2, '0');

export const date = (when: Date) =>
  `${when.getFullYear()}년 ${when.getMonth() + 1}월 ${when.getDate()}일`;
export const monthDay = (when: Date) => `${when.getMonth() + 1}월 ${when.getDate()}일`;
export const dayAndTime = (when: Date) => `${monthDay(when)} ${two(when.getHours())}:${two(when.getMinutes())}`;
/** A day in little room. An earlier year is told without the day. */
export function shortDate(when: Date, now = new Date()) {
  const days = daysBetween(when, now);
  if (days === 0) return '오늘';
  if (days === 1) return '어제';
  return when.getFullYear() === now.getFullYear() ? monthDay(when) : `${when.getFullYear()}년 ${when.getMonth() + 1}월`;
}

/** A time that is coming: `07:20`, `내일 07:20`, `1월 3일 07:20`. */
export function until(when: Date, now = new Date()) {
  const time = `${two(when.getHours())}:${two(when.getMinutes())}`;
  const days = daysBetween(now, when);
  if (days === 0) return time;
  if (days === 1) return `내일 ${time}`;
  return `${monthDay(when)} ${time}`;
}

/** A time that has passed: `방금`, `5분 전`, `3시간 전`, `어제`, `3일 전`, a date. */
export function ago(when: Date, now = new Date()) {
  const minutes = Math.floor((now.getTime() - when.getTime()) / 60_000);
  if (minutes < 1) return '방금';
  if (minutes < 60) return `${minutes}분 전`;
  const days = daysBetween(when, now);
  if (days === 0) return `${Math.floor(minutes / 60)}시간 전`;
  if (days === 1) return '어제';
  if (days < 7) return `${days}일 전`;
  return date(when);
}

/** The size of a file as one reads it, never as zero. */
export function fileSize(bytes: number) {
  if (bytes < 1_000_000) return `${count(Math.max(1, Math.round(bytes / 1000)))}KB`;
  return bytes < 1_000_000_000 ? `${(bytes / 1_000_000).toFixed(1)}MB` : `${(bytes / 1_000_000_000).toFixed(1)}GB`;
}
