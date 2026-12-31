// What the server tells about the resources: `src/schema.rs`.

import { type Lang } from '@aster/kit';

export type Json = null | boolean | number | string | Json[] | { [name: string]: Json };
export type Fields = Record<string, Json>;
export type Labels = Partial<Record<Lang, string>>;

export interface EnumValue {
  value: Json;
  /** In the one language that the developers have written it in. */
  label: string | null;
  labels: Labels | null;
}
export interface TypeDoc {
  kind: string;
  values: EnumValue[] | null;
  item: TypeDoc | null;
  min: number | string | null;
  max: number | string | null;
  min_length: number | null;
  max_length: number | null;
}
interface Named {
  name: string;
  labels: Labels;
}
export interface FieldDoc extends Named {
  type: TypeDoc;
  computed: boolean;
  filterable: boolean;
  sortable: boolean;
}
export interface RelationshipDoc extends Named {
  to: string;
  many: boolean;
  /** Whether this record has the key of the other one. */
  owner: boolean;
  /** The field of this record with the key. */
  attribute: string | null;
  /** The field of the other records with the key of this one. */
  there: string | null;
}
export interface InputDoc extends Named {
  type: TypeDoc;
  required: boolean;
  nullable: boolean;
  sensitive: boolean;
  /** What the action uses when nothing is given. */
  default: Json;
  /** The resource whose key it is. */
  to: string | null;
}
export interface ActionDoc extends Named {
  type: 'create' | 'update' | 'destroy' | 'action';
  primary: boolean;
  /** The input of a generic action that is the key of a record. */
  about: string | null;
  inputs: InputDoc[];
}
export interface ViewDoc extends Named {
  primary: boolean;
  by_offset: boolean;
}
export interface StatesDoc {
  field: string | null;
  states: Named[];
  transitions: { action: string; from: string[]; to: string[] }[];
}
export interface ResourceDoc extends Named {
  id: string;
  key: string[];
  /** The fields that say which record it is. */
  title: string[];
  fields: FieldDoc[];
  relationships: RelationshipDoc[];
  states: StatesDoc[];
  views: ViewDoc[];
  actions: ActionDoc[];
}
/** A part of the pages that owners give to others, see `Section` in `src/access.rs`. */
export type Section = 'records' | 'jobs' | 'developer';
export interface SchemaDoc {
  title: string;
  me: { name: string | null; sign_out: string | null; owner: boolean; sections: Section[] };
  /** All sections that there are, for owners. */
  sections?: Section[];
  domains: (Named & { id: string; resources: string[] })[];
  resources: ResourceDoc[];
  jobs: boolean;
  /** How many bytes a file can have. */
  max_upload: number;
}

/** `paid_at` as `Paid at`, for what has no name in any language. */
export function readable(name: string): string {
  const words = name.replace(/([a-z])([A-Z])/g, '$1 $2').replaceAll(/[_-]+/g, ' ').trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}
export function nameOf(labels: Labels | null | undefined, name: string, lang: Lang): string {
  return labels?.[lang] ?? labels?.en ?? readable(name);
}
export const called = (named: Named, lang: Lang) => nameOf(named.labels, named.name, lang);

/** The name of a value of an enum. */
export function valueName(type: TypeDoc, value: Json, lang: Lang): string {
  const known = type.values?.find((one) => one.value === value);
  return known?.labels?.[lang] ?? known?.labels?.en ?? known?.label ?? readable(String(value));
}
/** The key of a record, when it can be seen. */
export function keyOf(resource: ResourceDoc, record: Fields): Fields | null {
  const pairs = resource.key.map((name) => [name, record[name] ?? null] as const);
  return pairs.length > 0 && pairs.every(([, value]) => value !== null) ? Object.fromEntries(pairs) : null;
}
/** The beginning of a key, which is enough to tell records apart. */
export function shortKey(resource: ResourceDoc, record: Fields): string {
  const key = resource.key.map((name) => String(record[name] ?? '')).join(', ');
  return (key.length > 12 ? key.slice(0, 8) : key) || '—';
}
/** What to call a record: by its name, and otherwise by what it is, `Order 3f2a9c1e`. */
export function titleOf(resource: ResourceDoc, record: Fields, lang: Lang): string {
  for (const name of resource.title) {
    const text = record[name];
    if ((typeof text === 'string' && text.trim() !== '') || typeof text === 'number') return String(text);
  }
  return `${called(resource, lang)} ${shortKey(resource, record)}`;
}
/** The relationship that a field is the key of. */
export const ownerOf = (resource: ResourceDoc, field: string) =>
  resource.relationships.find((one) => one.owner && one.attribute === field);
/** Whether a field only has the address of a file in another one, such as `photo_url` for `photo`. */
export const isAddress = (resource: ResourceDoc, field: string) =>
  resource.fields.some((other) => other.type.kind === 'attachment' && field === `${other.name}_url`);

/** Whether the state of a record lets an action run. Without a record, or without states, it is always so. */
export function fits(resource: ResourceDoc, action: ActionDoc, record: Fields): boolean {
  return resource.states.every((machine) => {
    const transitions = machine.transitions.filter((one) => one.action === action.name);
    if (transitions.length === 0 || machine.field === null) return true;
    const state = record[machine.field];
    // An empty list, or `*`, means every state.
    return transitions.some(({ from }) => from.length === 0 || from.includes('*') || from.includes(String(state)));
  });
}
export const isAboutRecord = (action: ActionDoc) =>
  action.type === 'update' || action.type === 'destroy' || (action.type === 'action' && action.about !== null);

const FINAL = /^(destroy|delete|remove|cancel|refund|revoke|close|ban|block|archive|terminate|reject|void|purge|expire)(_|$)/;
/** What can not simply be taken back, as far as its name tells. */
export const isFinal = (action: ActionDoc) => action.type === 'destroy' || FINAL.test(action.name);

// ------------------------------------------------------------------------------------------- Addresses

export const paths = {
  home: '/',
  jobs: '/jobs',
  people: '/permissions',
  developer: '/developer',
  data: '/developer/data',
  /** How an action works. Its id is that of its resource, with its name. */
  works: (resource: string, action: string) => `/developer/action/${encodeURIComponent(`${resource}.${action}`)}`,
  list: (resource: ResourceDoc, search = '') => `/r/${encodeURIComponent(resource.id)}${search}`,
  record: (resource: ResourceDoc, key: Fields) => {
    const values = resource.key.map((name) => encodeURIComponent(String(key[name])));
    return `/r/${encodeURIComponent(resource.id)}/${values.join(',')}`;
  },
};
/** The key from an address, as the texts that are in it. */
export function keyFrom(resource: ResourceDoc, text: string): Fields {
  const values = resource.key.length === 1 ? [text] : text.split(',');
  return Object.fromEntries(resource.key.map((name, index) => [name, values[index] ?? '']));
}
