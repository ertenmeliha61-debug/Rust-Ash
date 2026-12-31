import { type Column } from '@aster/ui';

import {
  called,
  type FieldDoc,
  type Fields,
  isAddress,
  ownerOf,
  type RelationshipDoc,
  type ResourceDoc,
  shortKey,
  titleOf,
} from '@/lib/schema';
import { isLong, isMoment, isNested, isNumber, isState } from '@/lib/values';
import { type useWords } from '@/lib/words';
import styles from '@/Admin.module.css';

import { RecordLink, Shown } from './Shown';

type Part = { field: FieldDoc } | { relationship: RelationshipDoc };
const nameOf = (part: Part) => ('field' in part ? part.field.name : part.relationship.name);

const isDate = ({ type }: FieldDoc) => isMoment(type) || type.kind === 'date';
/** The time that a record is known by: when it was made, and not when something else has happened to it. */
const MAIN_DATE = /^(inserted|created|placed|written|ordered|paid|sent|published|confirmed|occurred|happened|started|booked)_(at|on)$/;
export const mainDate = (resource: ResourceDoc) =>
  resource.fields.find((field) => isDate(field) && MAIN_DATE.test(field.name));
/** The amount that matters most, the best names first. */
const TOTALS = [
  /^(grand_)?total$/,
  /^(amount|price|balance|spent|revenue|sum)$/,
  /(^|_)(total|amount|price|balance|spent|revenue|sum)$/,
];
const COUNT = /(^|_)(count|quantity|stock|items|size)$/;

/**
 * What a table shows of its records: the name, the state, whom they belong to, amounts and the date. The rest only
 * comes when there is room for it, and what helps nobody, like the key of a record without a name, never does.
 */
export function partsOf(resource: ResourceDoc, resources: ResourceDoc[], most: number, without?: string): Part[] {
  const fields = resource.fields.filter(
    (field) =>
      !resource.key.includes(field.name) &&
      field.name !== without &&
      !ownerOf(resource, field.name) &&
      field.type.kind !== 'uuid' &&
      !isNested(field.type) &&
      !isAddress(resource, field.name),
  );
  const hasName = (relationship: RelationshipDoc) =>
    !!resources.find((other) => other.id === relationship.to)?.title.length;
  const owners = resource.relationships.filter(
    (one) => one.owner && one.name !== without && one.attribute !== without && hasName(one),
  );
  const isTitle = (field: FieldDoc) => resource.title.includes(field.name);
  const long = fields.filter((field) => isLong(field.name, field.type));
  const short = fields.filter((field) => !long.includes(field));
  const numbers = short.filter((field) => isNumber(field.type) && !isTitle(field));
  const total = TOTALS.map((names) => numbers.find((field) => names.test(field.name))).find(Boolean);
  const count = numbers.find((field) => COUNT.test(field.name) && field !== total);
  const dates = short.filter(isDate);
  const date = mainDate(resource);
  const state = short.find(isState);
  const rest = short.filter((field) => !isNumber(field.type) && !isDate(field) && !isTitle(field) && field !== state);
  const choices = rest.filter((field) => ['enum', 'boolean'].includes(field.type.kind));
  const texts = rest.filter((field) => !choices.includes(field));

  const chosen: Part[] = [];
  const add = (parts: (FieldDoc | undefined)[], limit = most) => {
    for (const field of parts) {
      const isNew = field && !chosen.some((part) => 'field' in part && part.field === field);
      if (isNew && chosen.length < limit) chosen.push({ field });
    }
  };
  add([short.find((field) => field.name === resource.title[0]), state]);
  for (const relationship of owners.slice(0, 2)) if (chosen.length < most) chosen.push({ relationship });
  add([total, date, count, ...short.filter(isTitle), ...choices]);
  // Enough to tell records apart. More of them only makes the table wide.
  add([...texts, ...numbers, ...long, ...dates], Math.min(most, 5));

  const group = (part: Part) => {
    if ('relationship' in part) return 2;
    if (isTitle(part.field)) return 0;
    if (part.field === state) return 1;
    if (long.includes(part.field)) return 3;
    return isDate(part.field) ? 6 : isNumber(part.field.type) ? 5 : 4;
  };
  const place = (part: Part) => ('field' in part ? resource.fields.indexOf(part.field) : 0);
  return chosen.sort((a, b) => group(a) - group(b) || place(a) - place(b));
}

export interface Columns {
  columns: Column<Fields>[];
  /** What the server is asked for. */
  fields: string[];
}
export function columnsOf(
  resource: ResourceDoc,
  resources: ResourceDoc[],
  { lang }: ReturnType<typeof useWords>,
  { most, without, sortable = true }: { most: number; without?: string; sortable?: boolean },
): Columns {
  const title = resource.fields.find((field) => field.name === resource.title[0]);
  const parts = partsOf(resource, resources, title ? most : most - 1, without);
  const columns = parts.map((part): Column<Fields> => {
    if ('relationship' in part) {
      const { relationship } = part;
      const to = resources.find((one) => one.id === relationship.to);
      const name = to?.fields.find((field) => field.name === to.title[0] && field.sortable);
      return {
        id: name ? `${relationship.name}.${name.name}` : relationship.name,
        header: called(relationship, lang),
        sortable: sortable && name !== undefined,
        cell: (record) => <RecordLink resource={to} record={record[relationship.name]} />,
      };
    }
    const { field } = part;
    const isText = ['string', 'ci_string'].includes(field.type.kind) && field !== title;
    return {
      id: field.name,
      header: called(field, lang),
      sortable: sortable && field.sortable,
      numeric: isNumber(field.type),
      nowrap: !isText,
      truncate: isText,
      cellTitle: isText ? (record) => String(record[field.name] ?? '') : undefined,
      className: isMoment(field.type) ? styles.quiet : undefined,
      cell: (record) =>
        field === title ? (
          <RecordLink resource={resource} record={record}>
            <span className={styles.name}>{titleOf(resource, record, lang)}</span>
          </RecordLink>
        ) : (
          <Shown field={field} value={record[field.name]} />
        ),
    };
  });
  if (!title) {
    columns.unshift({
      id: resource.key[0] ?? 'key',
      header: 'ID',
      nowrap: true,
      width: '1%',
      cell: (record) => (
        <RecordLink resource={resource} record={record}>
          <span className={styles.key}>{shortKey(resource, record)}</span>
        </RecordLink>
      ),
    });
  }
  return { columns, fields: [...parts.map(nameOf), ...resource.title] };
}
