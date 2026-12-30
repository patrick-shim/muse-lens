// Numbers and times as the screens say them. Times arrive in UTC and are shown local.
import { spoken } from './language';
import { say } from './say';

// The same in every language of the screens.
const numbers = new Intl.NumberFormat('en-US');

export const count = (value: number) => numbers.format(value);

export const secondsPerPhoto = (seconds: number) =>
  say('{seconds} sec a photo', { seconds: numbers.format(Math.round(seconds * 10) / 10) });

/** The name of a profile everywhere: the account, and the folder it is saved in. */
export const profileLabel = (name: string, folder?: string | null) =>
  folder && folder !== name ? `${name} (${folder})` : name;

/** How long something still takes: `12 sec`, `3 min`, `1 hr 5 min`. */
export function lasting(seconds: number) {
  const whole = Math.max(0, Math.round(seconds));
  if (whole < 60) return say('{seconds} sec', { seconds: whole });
  const minutes = Math.round(whole / 60);
  if (minutes < 60) return say('{minutes} min', { minutes });
  const hours = Math.floor(minutes / 60);
  return minutes % 60 ? say('{hours} hr {minutes} min', { hours, minutes: minutes % 60 }) : say('{hours} hr', { hours });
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

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const parts = (when: Date) => ({ year: when.getFullYear(), month: spoken() === 'en' ? MONTHS[when.getMonth()]! : when.getMonth() + 1, day: when.getDate() });
const of = ({ year, month, day }: ReturnType<typeof parts>) => ({
  date: () => say('{month} {day}, {year}', { day, month, year }),
  monthDay: () => say('{month} {day}', { day, month }),
  month: () => say('{month} {year}', { month, year }),
});
export const date = (when: Date) => of(parts(when)).date();
export const monthDay = (when: Date) => of(parts(when)).monthDay();
export const dayAndTime = (when: Date) => `${monthDay(when)} ${two(when.getHours())}:${two(when.getMinutes())}`;
/** A day in little room. An earlier year is told without the day. */
export function shortDate(when: Date, now = new Date()) {
  const days = daysBetween(when, now);
  if (days === 0) return say('Today');
  if (days === 1) return say('Yesterday');
  return when.getFullYear() === now.getFullYear() ? monthDay(when) : of(parts(when)).month();
}

const clock = (when: Date) => `${two(when.getHours())}:${two(when.getMinutes())}`;
/** A time that is coming: `07:20`, `tomorrow 07:20`, `Jan 3 07:20`. */
export function until(when: Date, now = new Date()) {
  const days = daysBetween(now, when);
  if (days === 0) return clock(when);
  if (days === 1) return say('tomorrow {time}', { time: clock(when) });
  return dayAndTime(when);
}
/** The same within a sentence: `at 07:20`, `tomorrow at 07:20`, `on Jan 3 at 07:20`. */
export function atTime(when: Date, now = new Date()) {
  const [days, time] = [daysBetween(now, when), clock(when)];
  if (days === 0) return say('at {time}', { time });
  if (days === 1) return say('tomorrow at {time}', { time });
  return say('on {day} at {time}', { time, day: monthDay(when) });
}

/** A time that has passed: `just now`, `5 min ago`, `3 hr ago`, `yesterday`, `3 days ago`, a date. */
export function ago(when: Date, now = new Date()) {
  const minutes = Math.floor((now.getTime() - when.getTime()) / 60_000);
  if (minutes < 1) return say('just now');
  if (minutes < 60) return say('{minutes} min ago', { minutes });
  const days = daysBetween(when, now);
  if (days === 0) return say('{hours} hr ago', { hours: Math.floor(minutes / 60) });
  if (days === 1) return say('yesterday');
  if (days < 7) return say('{days} days ago', { days });
  return date(when);
}

/** The size of a file as one reads it, never as zero. */
export function fileSize(bytes: number) {
  if (bytes < 1_000_000) return `${count(Math.max(1, Math.round(bytes / 1000)))}KB`;
  return bytes < 1_000_000_000 ? `${(bytes / 1_000_000).toFixed(1)}MB` : `${(bytes / 1_000_000_000).toFixed(1)}GB`;
}
