// How values are written for people.

import { type FieldDoc, type Json, type TypeDoc } from './schema';

const NUMBERS = new Set(['integer', 'float', 'decimal']);
const MOMENTS = new Set(['datetime', 'utc_datetime', 'utc_datetime_usec', 'naive_datetime']);
const OBJECTS = new Set(['attachment', 'file', 'map', 'struct', 'embedded_resource', 'resource', 'union', 'keyword', 'tuple', 'term', 'unknown']);
export const isNumber = (type: TypeDoc) => NUMBERS.has(type.kind);
export const isMoment = (type: TypeDoc) => MOMENTS.has(type.kind);
/** What has parts of its own, which only the page of a record has room for. */
export const isNested = (type: TypeDoc): boolean =>
  OBJECTS.has(type.kind) || (type.kind === 'array' && (type.item === null || isNested(type.item)));
const LONG = /^(description|notes?|body|content|comments?|message|text|memo|summary|bio|remarks?|reason|details?)$/;
export const isLong = (name: string, type: TypeDoc) =>
  type.kind === 'string' && (LONG.test(name) || (type.max_length ?? 0) > 200);

/** Numbers that are names: `2026` is not `2,026`. */
const NAMES = /(^|_)(number|code|year|id|zip|postcode|phone)$/;
export function numberText(value: Json, name: string, locale: string): string {
  const text = String(value);
  if (NAMES.test(name) || !/^-?\d+(\.\d+)?$/.test(text)) return text;
  const digits = text.split('.')[1]?.length ?? 0;
  const format = new Intl.NumberFormat(locale, { minimumFractionDigits: digits, maximumFractionDigits: digits });
  // As a text, a long decimal keeps all of its digits.
  return format.format(text as unknown as number);
}
export function dayText(value: string, locale: string): string {
  const [year, month, day] = value.split('-').map(Number);
  if (!year || !month || !day) return value;
  return new Intl.DateTimeFormat(locale, { year: 'numeric', month: 'short', day: 'numeric' }).format(new Date(year, month - 1, day));
}
export function momentText(value: string, locale: string): string {
  const time = new Date(value);
  if (Number.isNaN(time.getTime())) return value;
  return new Intl.DateTimeFormat(locale, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).format(time);
}

const GOOD = /^(paid|active|done|completed?|shipped|delivered|published|approved|succeeded|success|resolved|verified|enabled|confirmed|fulfilled)$/;
const BAD = /^(failed|rejected|dead|blocked|banned|overdue|error|expired|declined)$/;
const OPEN = /^(open|pending|waiting|new|draft|unpaid|on_hold|review|processing|in_progress|scheduled)$/;
const OVER = /^(cancell?ed|closed|archived|inactive|disabled|refunded|deleted|ended)$/;
/** The colour of a state. Values that are no states stay grey. */
export function toneOf(value: Json): 'ok' | 'bad' | 'warn' | 'neutral' {
  const name = String(value).toLowerCase();
  if (GOOD.test(name)) return 'ok';
  if (BAD.test(name)) return 'bad';
  if (OPEN.test(name)) return 'warn';
  return 'neutral';
}
export const isState = (field: FieldDoc) =>
  field.type.kind === 'enum' &&
  (/(^|_)(status|state|stage|phase)$/.test(field.name) ||
    !!field.type.values?.some((one) => [GOOD, BAD, OPEN, OVER].some((words) => words.test(String(one.value)))));
