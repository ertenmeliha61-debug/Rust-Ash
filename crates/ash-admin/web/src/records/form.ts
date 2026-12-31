// Forms that are made from the inputs of an action: what each one starts with, what is wrong with it, and what is sent.

import { type ActionDoc, type Fields, type InputDoc, type Json } from '@/lib/schema';
import { type Word } from '@/lib/words';
import { isLong } from '@/lib/values';

export type Control =
  | 'reference'
  | 'choice'
  | 'choices'
  | 'switch'
  | 'yesno'
  | 'integer'
  | 'decimal'
  | 'text'
  | 'long'
  | 'secret'
  | 'date'
  | 'moment'
  | 'time'
  | 'tags'
  | 'file'
  | 'json';
/** What people edit: a text, a yes or no, several texts, or files. */
export type Draft = string | boolean | string[] | File[];
export type Drafts = Record<string, Draft>;
export interface Wrong {
  word: Word;
  n?: string | number;
}

export function controlOf(input: InputDoc): Control {
  const { type } = input;
  if (input.sensitive) return 'secret';
  if (input.to) return 'reference';
  switch (type.kind) {
    case 'enum':
      return 'choice';
    case 'boolean':
      return input.nullable ? 'yesno' : 'switch';
    case 'integer':
      return 'integer';
    case 'decimal':
    case 'float':
      return 'decimal';
    case 'date':
      return 'date';
    case 'time':
    case 'time_usec':
      return 'time';
    case 'datetime':
    case 'utc_datetime':
    case 'utc_datetime_usec':
    case 'naive_datetime':
      return 'moment';
    case 'string':
    case 'ci_string':
    case 'atom':
    case 'uuid':
    case 'binary':
    case 'duration':
      return isLong(input.name, type) ? 'long' : 'text';
    case 'file':
      return 'file';
    case 'array':
      if (type.item?.kind === 'file') return 'file';
      if (type.item?.kind === 'enum') return 'choices';
      return type.item && ['string', 'ci_string', 'atom', 'uuid'].includes(type.item.kind) ? 'tags' : 'json';
    default:
      return 'json';
  }
}
function draftOf(input: InputDoc, value: Json | undefined): Draft {
  const control = controlOf(input);
  if (control === 'secret') return '';
  if (control === 'file') return [];
  if (control === 'switch') return value === true;
  if (control === 'tags' || control === 'choices') return Array.isArray(value) ? value.map(String) : [];
  if (value === null || value === undefined) return '';
  if (control === 'json') return JSON.stringify(value, null, 2);
  if (control === 'time') return String(value).slice(0, 5);
  return String(value);
}
/** What the form begins with: what the record has now, and otherwise the defaults of the action. */
export function begin(action: ActionDoc, record: Fields | null): Drafts {
  const known = action.type === 'update' ? record : null;
  return Object.fromEntries(
    action.inputs.map((input) => [input.name, draftOf(input, known?.[input.name] ?? input.default)]),
  );
}
export const isEmpty = (draft: Draft | undefined) =>
  draft === undefined || (typeof draft === 'string' ? draft.trim() === '' : Array.isArray(draft) && draft.length === 0);

/** What is wrong with an input, as far as this can be known here. The server has the last word. */
export function check(input: InputDoc, draft: Draft | undefined): Wrong | null {
  const { type } = input;
  const control = controlOf(input);
  if (isEmpty(draft)) return input.required ? { word: 'form.required' } : null;
  if (Array.isArray(draft) || typeof draft === 'boolean' || draft === undefined) return null;
  const text = draft.trim();
  if (control === 'integer' || control === 'decimal') {
    if (control === 'integer' && !/^[+-]?\d+$/.test(text)) return { word: 'form.integer' };
    if (!/^[+-]?(\d+(\.\d*)?|\.\d+)$/.test(text)) return { word: 'form.number' };
    if (type.min !== null && Number(text) < Number(type.min)) return { word: 'form.min', n: type.min };
    if (type.max !== null && Number(text) > Number(type.max)) return { word: 'form.max', n: type.max };
  }
  if (control === 'text' || control === 'long' || control === 'secret') {
    const length = [...draft].length;
    if (type.min_length !== null && length < type.min_length) return { word: 'form.minLength', n: type.min_length };
    if (type.max_length !== null && length > type.max_length) return { word: 'form.maxLength', n: type.max_length };
  }
  if (control === 'json') {
    let value: unknown;
    try {
      value = JSON.parse(draft);
    } catch {
      return { word: 'form.json' };
    }
    if (type.kind === 'array') return Array.isArray(value) ? null : { word: 'form.jsonList' };
    const isObject = typeof value === 'object' && value !== null && !Array.isArray(value);
    if (['map', 'struct', 'embedded_resource', 'keyword'].includes(type.kind) && !isObject) {
      return { word: 'form.jsonObject' };
    }
  }
  return null;
}
function valueOf(input: InputDoc, draft: Draft): Json {
  if (typeof draft === 'boolean') return draft;
  if (Array.isArray(draft)) return draft.filter((one) => typeof one === 'string');
  if (isEmpty(draft)) return null;
  const text = draft.trim();
  switch (controlOf(input)) {
    case 'yesno':
      return text === 'true';
    case 'integer':
      return Number.isSafeInteger(Number(text)) ? Number(text) : text;
    case 'decimal':
      // A decimal is sent as it was written, since a number can not have all of its digits.
      return input.type.kind === 'float' ? Number(text) : text;
    case 'time':
      return text.length === 5 ? `${text}:00` : text;
    case 'choice':
      return input.type.values?.find((one) => String(one.value) === text)?.value ?? text;
    case 'json':
      return JSON.parse(draft) as Json;
    case 'secret':
      return draft;
    default:
      return text;
  }
}
/** What to send: everything that has a value, and for an update only what was changed. */
export function inputFrom(action: ActionDoc, drafts: Drafts, first: Drafts): Fields {
  const input: Fields = {};
  for (const one of action.inputs) {
    if (controlOf(one) === 'file') continue;
    const draft = drafts[one.name] ?? '';
    const isSame = JSON.stringify(draft) === JSON.stringify(first[one.name]);
    if (isSame && action.type === 'update' && !(one.required && !isEmpty(draft))) continue;
    // Leaving something out lets the action use its default. A switch that nobody has touched says nothing.
    if (isSame && typeof draft === 'boolean' && !one.required) continue;
    if (isEmpty(draft) && action.type !== 'update') continue;
    if (isEmpty(draft) && controlOf(one) === 'secret') continue;
    input[one.name] = valueOf(one, draft);
  }
  return input;
}
/** The files to send, with the names of their inputs. They are no JSON. */
export function filesFrom(action: ActionDoc, drafts: Drafts): [string, File][] {
  return action.inputs.flatMap(({ name }) => {
    const draft = drafts[name];
    const files = Array.isArray(draft) ? draft.filter((one) => typeof one !== 'string') : [];
    return files.map((file): [string, File] => [name, file]);
  });
}
