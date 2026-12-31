// Calendar arithmetic for the date pickers, without a date library.
//
// Dates are plain `Date` objects in local time. A day is the local midnight
// that starts it; every function here that returns a day returns that
// midnight, built from year, month and day (never by adding milliseconds,
// which would drift by an hour across a daylight-saving change). Months are
// numbered as `Date` numbers them, 0 for January. Weekdays too: 0 is Sunday.

/** A weekday, as `Date.getDay()` numbers it: 0 is Sunday, 1 Monday, … 6 Saturday. */
export type Weekday = 0 | 1 | 2 | 3 | 4 | 5 | 6;

/**
 * The local date of the given year, month and day (and time). Days and
 * months past the end roll over (`makeDate(2026, 0, 32)` is February 1st);
 * years below 100 are years below 100, not 19xx as `new Date(y, …)` has it.
 */
export function makeDate(year: number, month: number, day: number, hours = 0, minutes = 0): Date {
  const d = new Date(2000, 0, 1, hours, minutes, 0, 0);
  d.setFullYear(year, month, day);
  return d;
}

/** Whether the year has a February 29th (Gregorian: every 4th, not every 100th, but every 400th). */
export function isLeapYear(year: number): boolean {
  return (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
}

const MONTH_DAYS = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] as const;

/** How many days the month has; `month` may run past 0–11 (13 is February of the next year). */
export function daysInMonth(year: number, month: number): number {
  const y = year + Math.floor(month / 12);
  const m = ((month % 12) + 12) % 12;
  return m === 1 && isLeapYear(y) ? 29 : MONTH_DAYS[m]!;
}

/** The midnight that starts the day of `d`. */
export function startOfDay(d: Date): Date {
  return makeDate(d.getFullYear(), d.getMonth(), d.getDate());
}

/** The last millisecond of the day of `d` (23:59:59.999). */
export function endOfDay(d: Date): Date {
  const end = startOfDay(d);
  end.setHours(23, 59, 59, 999);
  return end;
}

/** The day `n` days after the day of `d` (before it when `n` is negative). */
export function addDays(d: Date, n: number): Date {
  return makeDate(d.getFullYear(), d.getMonth(), d.getDate() + n);
}

/**
 * The same day `n` months later, or the last day of that month when it is
 * shorter: January 31st plus one month is February 28th (29th in a leap year).
 */
export function addMonths(d: Date, n: number): Date {
  const total = d.getFullYear() * 12 + d.getMonth() + n;
  const year = Math.floor(total / 12);
  const month = total - year * 12;
  return makeDate(year, month, Math.min(d.getDate(), daysInMonth(year, month)));
}

/** The first day of the month of `d`. */
export function startOfMonth(d: Date): Date {
  return makeDate(d.getFullYear(), d.getMonth(), 1);
}

/** The last day of the month of `d`. */
export function endOfMonth(d: Date): Date {
  return makeDate(d.getFullYear(), d.getMonth(), daysInMonth(d.getFullYear(), d.getMonth()));
}

/** The first day of the week of `d`, weeks starting on `weekStartsOn`. */
export function startOfWeek(d: Date, weekStartsOn: Weekday): Date {
  return addDays(d, -((d.getDay() - weekStartsOn + 7) % 7));
}

/** The last day of the week of `d`, weeks starting on `weekStartsOn`. */
export function endOfWeek(d: Date, weekStartsOn: Weekday): Date {
  return addDays(startOfWeek(d, weekStartsOn), 6);
}

/** A number that orders days: equal for two times of the same day. */
export function dayNumber(d: Date): number {
  return d.getFullYear() * 512 + d.getMonth() * 32 + d.getDate();
}

/** Negative, zero or positive as the day of `a` is before, the same as, or after the day of `b`. */
export function compareDays(a: Date, b: Date): number {
  return dayNumber(a) - dayNumber(b);
}

export function isSameDay(a: Date | null | undefined, b: Date | null | undefined): boolean {
  return !!a && !!b && compareDays(a, b) === 0;
}

export function isSameMonth(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth();
}

/** How many months from the month of `a` to the month of `b` (negative when `b` is earlier). */
export function monthsBetween(a: Date, b: Date): number {
  return (b.getFullYear() - a.getFullYear()) * 12 + b.getMonth() - a.getMonth();
}

/** The two days in order, earlier first. */
export function orderDays(a: Date, b: Date): [Date, Date] {
  return compareDays(a, b) <= 0 ? [a, b] : [b, a];
}

/** Whether the day of `d` lies between the days of `a` and `b`, both included, in either order. */
export function isDayBetween(d: Date, a: Date, b: Date): boolean {
  const [lo, hi] = orderDays(a, b);
  return compareDays(d, lo) >= 0 && compareDays(d, hi) <= 0;
}

/** The day of `d`, moved inside [min, max] (by day) where it lies outside. */
export function clampDay(d: Date, min?: Date | null, max?: Date | null): Date {
  if (min && compareDays(d, min) < 0) return startOfDay(min);
  if (max && compareDays(d, max) > 0) return startOfDay(max);
  return startOfDay(d);
}

export interface DayLimits {
  /** The first day that may be chosen. */
  min?: Date | null;
  /** The last day that may be chosen. */
  max?: Date | null;
  /** Any other day that may not be chosen (a holiday, a freeze). */
  isDisabled?: (day: Date) => boolean;
}

/** Whether the day may not be chosen: before `min`, after `max`, or refused by `isDisabled`. */
export function isDayDisabled(d: Date, { min, max, isDisabled }: DayLimits): boolean {
  if (min && compareDays(d, min) < 0) return true;
  if (max && compareDays(d, max) > 0) return true;
  return isDisabled ? isDisabled(startOfDay(d)) : false;
}

/**
 * The days a month shows, as six weeks of seven days: the week of the 1st
 * first, then on, into the next month. Always six rows, so a calendar keeps
 * its height from month to month.
 */
export function monthGrid(year: number, month: number, weekStartsOn: Weekday): Date[][] {
  const first = startOfWeek(makeDate(year, month, 1), weekStartsOn);
  return Array.from({ length: 6 }, (_, w) =>
    Array.from({ length: 7 }, (_, i) =>
      makeDate(first.getFullYear(), first.getMonth(), first.getDate() + w * 7 + i),
    ),
  );
}

const pad = (n: number, width = 2) => String(n).padStart(width, '0');

/** `YYYY-MM-DD`, in local time. */
export function formatISODate(d: Date): string {
  return `${pad(d.getFullYear(), 4)}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** `HH:MM`, 24 hours, in local time. */
export function formatTime(d: Date): string {
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/**
 * The day written `YYYY-MM-DD` (`-`, `/` or `.` between the parts; month and
 * day may have one digit), or null when the text is not a date that exists:
 * `2026-02-29` is null, `2028-02-29` is not.
 */
export function parseISODate(text: string): Date | null {
  const m = /^\s*(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})\s*$/.exec(text);
  if (!m) return null;
  const year = Number(m[1]);
  const month = Number(m[2]) - 1;
  const day = Number(m[3]);
  if (month < 0 || month > 11 || day < 1 || day > daysInMonth(year, month)) return null;
  return makeDate(year, month, day);
}

/** Hours and minutes written `HH:MM` (or `H:MM`, 24 hours), or null. */
export function parseTime(text: string): { hours: number; minutes: number } | null {
  const m = /^\s*(\d{1,2}):(\d{2})\s*$/.exec(text);
  if (!m) return null;
  const hours = Number(m[1]);
  const minutes = Number(m[2]);
  if (hours > 23 || minutes > 59) return null;
  return { hours, minutes };
}

/**
 * A date and, optionally, a time: `YYYY-MM-DD`, `YYYY-MM-DD HH:MM` or
 * `YYYY-MM-DDTHH:MM`. Without a time, `time` gives it (midnight by default).
 * Null when either part is not valid.
 */
export function parseDateTime(
  text: string,
  time: { hours: number; minutes: number } = { hours: 0, minutes: 0 },
): Date | null {
  const m = /^\s*(\S+?)(?:[\sT]+(\S+))?\s*$/.exec(text);
  if (!m?.[1]) return null;
  const day = parseISODate(m[1]);
  const t = m[2] === undefined ? time : parseTime(m[2]);
  if (!day || !t) return null;
  return makeDate(day.getFullYear(), day.getMonth(), day.getDate(), t.hours, t.minutes);
}

/** The same day of `day`, at the hours and minutes of `time`. */
export function withTimeOf(day: Date, time: { hours: number; minutes: number }): Date {
  return makeDate(day.getFullYear(), day.getMonth(), day.getDate(), time.hours, time.minutes);
}

/** The names of the weekdays in the locale, in the order a week shows them. */
export function weekdayNames(
  locale: string | undefined,
  weekStartsOn: Weekday,
  width: 'narrow' | 'short' | 'long' = 'short',
): string[] {
  const format = new Intl.DateTimeFormat(locale, { weekday: width });
  // 1 January 2023 was a Sunday.
  return Array.from({ length: 7 }, (_, i) => format.format(makeDate(2023, 0, 1 + ((weekStartsOn + i) % 7))));
}
