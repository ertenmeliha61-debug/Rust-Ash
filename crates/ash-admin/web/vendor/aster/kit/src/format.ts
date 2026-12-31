// Formatting helpers; no DOM, no React. Times arrive as a Date, an RFC 3339
// string (protobuf JSON), milliseconds, or a protobuf Timestamp message.

/** A protobuf Timestamp as its message (connect-es) or as plain JSON. */
export interface TimestampLike {
  seconds: bigint | number | string;
  nanos?: number;
}

export type Time = TimestampLike | Date | string | number | undefined | null;

/** toDate reads a time in any of the forms it arrives in; null when there is none. */
export function toDate(ts: Time): Date | null {
  if (ts === undefined || ts === null || ts === '') return null;
  if (ts instanceof Date) return Number.isNaN(ts.getTime()) ? null : ts;
  if (typeof ts === 'string' || typeof ts === 'number') {
    const d = new Date(ts);
    return Number.isNaN(d.getTime()) ? null : d;
  }
  const seconds = Number(ts.seconds);
  const nanos = ts.nanos ?? 0;
  if (!Number.isFinite(seconds) || (seconds === 0 && nanos === 0)) return null;
  return new Date(seconds * 1000 + Math.round(nanos / 1e6));
}

const pad = (n: number, w = 2) => String(n).padStart(w, '0');

/** dateTime is local time as 2026-11-28 14:03:05: dense, the same in every language. */
export function dateTime(ts: Time): string {
  const d = toDate(ts);
  if (!d) return '';
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

const UNITS: readonly (readonly [Intl.RelativeTimeFormatUnit, number])[] = [
  ['year', 365 * 86400],
  ['month', 30 * 86400],
  ['week', 7 * 86400],
  ['day', 86400],
  ['hour', 3600],
  ['minute', 60],
  ['second', 1],
];

/** relTime is "3 minutes ago" in lang; '' without a time. */
export function relTime(ts: Time, lang = 'en', now = Date.now()): string {
  const d = toDate(ts);
  if (!d) return '';
  const secs = Math.round((d.getTime() - now) / 1000);
  const abs = Math.abs(secs);
  const rtf = new Intl.RelativeTimeFormat(lang, { numeric: 'auto', style: 'long' });
  if (abs < 10) return rtf.format(0, 'second');
  for (const [unit, size] of UNITS) {
    if (abs >= size) return rtf.format(Math.trunc(secs / size), unit);
  }
  return rtf.format(secs, 'second');
}

/** number writes a figure as the language does: 12,345.6 */
export function number(n: number | bigint, lang = 'en', digits = 0): string {
  return new Intl.NumberFormat(lang, { maximumFractionDigits: digits }).format(n);
}
