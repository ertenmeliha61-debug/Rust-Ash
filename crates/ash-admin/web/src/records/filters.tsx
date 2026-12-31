import { useQuery } from '@tanstack/react-query';
import { type FormEvent, useState } from 'react';

import { useKitText, urlCodecs, type UrlFields } from '@aster/kit';
import {
  AddChip,
  Button,
  DatePicker,
  Dialog,
  Field,
  FilterChip,
  formatISODate,
  Input,
  Menu,
  MenuCheck,
  MenuItem,
  MenuSub,
  parseISODate,
  useLingering,
} from '@aster/ui';

import { api } from '@/lib/api';
import { useResource } from '@/lib/context';
import {
  called,
  type FieldDoc,
  type Fields,
  isAddress,
  type Json,
  ownerOf,
  type RelationshipDoc,
  type ResourceDoc,
  titleOf,
  valueName,
} from '@/lib/schema';
import { dayText, isMoment, isNested, isNumber, isState } from '@/lib/values';
import { useWords } from '@/lib/words';
import styles from '@/Admin.module.css';

import { Reference } from './Inputs';

/**
 * What a field is filtered by, as it is in the address: the values of an enum, `true` or `false`, a text, the key of a
 * record, or the two ends of a range, of which one can be empty.
 */
export type Filters = Record<string, string[]>;
export type FilterField = { field: FieldDoc; relationship?: RelationshipDoc };

/** The fields that a list can be filtered by, those that are most useful first. */
export function filterFields(resource: ResourceDoc): FilterField[] {
  const known = resource.fields.filter((field) => field.filterable && !isNested(field.type));
  const usable = known.filter((field) => !resource.key.includes(field.name) && field.type.kind !== 'array');
  const all = usable.flatMap((field): FilterField[] => {
    const relationship = ownerOf(resource, field.name);
    if (isAddress(resource, field.name)) return [];
    if (!relationship && ['uuid', 'binary', 'time', 'time_usec', 'duration'].includes(field.type.kind)) return [];
    return [relationship ? { field, relationship } : { field }];
  });
  const rank = ({ field, relationship }: FilterField) => (isState(field) ? 0 : field.type.kind === 'enum' ? 1 : relationship ? 2 : 3);
  return all.sort((a, b) => rank(a) - rank(b));
}
export function urlFields(fields: FilterField[]): UrlFields<Filters> {
  return Object.fromEntries(
    fields.map(({ field }) => [field.name, { codec: urlCodecs.list(), default: [], key: `by.${field.name}` }]),
  );
}
const isRange = (field: FieldDoc) => isNumber(field.type) || isMoment(field.type) || field.type.kind === 'date';
const isDay = (field: FieldDoc) => isMoment(field.type) || field.type.kind === 'date';

/** The filter for the server. */
export function filterOf(fields: FilterField[], filters: Filters): Json | undefined {
  const all: Fields = {};
  for (const { field, relationship } of fields) {
    const values = filters[field.name] ?? [];
    if (values.every((value) => value === '')) continue;
    if (field.type.kind === 'enum') all[field.name] = { in: values };
    else if (field.type.kind === 'boolean') all[field.name] = { eq: values[0] === 'true' };
    else if (relationship) all[field.name] = { eq: values[0]! };
    else if (isRange(field)) {
      const [from = '', to = ''] = values;
      const range: Fields = {};
      if (from) range.gte = isMoment(field.type) ? edge(from, false) : from;
      if (to) range.lte = isMoment(field.type) ? edge(to, true) : to;
      all[field.name] = range;
    } else all[field.name] = { contains: values[0]! };
  }
  return Object.keys(all).length > 0 ? all : undefined;
}
/** The first or the last moment of a day, here. */
function edge(day: string, isEnd: boolean): string {
  const date = parseISODate(day);
  if (!date) return day; // The server reports a bad value in a bookmarked URL.
  if (isEnd) date.setHours(23, 59, 59, 999);
  return date.toISOString();
}

interface Props {
  fields: FilterField[];
  filters: Filters;
  onChange: (name: string, values: string[]) => void;
}
/** The filters that are set, and the menu to add one. */
export function FilterChips({ fields, filters, onChange }: Props) {
  const { t, lang } = useWords();
  const [editing, setEditing] = useState<FilterField | null>(null);
  if (fields.length === 0) return null;
  const nameOf = ({ field, relationship }: FilterField) => called(relationship ?? field, lang);
  const choices = ({ field }: FilterField) => {
    const values = filters[field.name] ?? [];
    if (field.type.kind === 'boolean') {
      return ['true', 'false'].map((value) => (
        <MenuCheck key={value} checked={values[0] === value} onCheckedChange={(on) => onChange(field.name, on ? [value] : [])}>
          {t(value === 'true' ? 'common.yes' : 'common.no')}
        </MenuCheck>
      ));
    }
    return field.type.values?.map((one) => {
      const value = String(one.value);
      const without = values.filter((other) => other !== value);
      return (
        <MenuCheck
          key={value}
          keepOpen
          checked={values.includes(value)}
          onCheckedChange={(on) => onChange(field.name, on ? [...without, value] : without)}
        >
          {valueName(field.type, one.value, lang)}
        </MenuCheck>
      );
    });
  };
  const hasChoices = ({ field }: FilterField) => field.type.kind === 'enum' || field.type.kind === 'boolean';
  return (
    <>
      {fields
        .filter(({ field }) => (filters[field.name] ?? []).some((value) => value !== ''))
        .map((one) => (
          <FilterChip
            key={one.field.name}
            label={nameOf(one)}
            value={<Told of={one} values={filters[one.field.name]!} />}
            menu={
              hasChoices(one) ? (
                choices(one)
              ) : (
                <MenuItem onSelect={() => setEditing(one)}>{t('list.filterBy', { name: nameOf(one) })}</MenuItem>
              )
            }
            removeLabel={t('list.remove', { name: nameOf(one) })}
            onRemove={() => onChange(one.field.name, [])}
          />
        ))}
      <Menu trigger={<AddChip name="add-filter">{t('list.filter')}</AddChip>}>
        {fields.map((one) =>
          hasChoices(one) ? (
            <MenuSub key={one.field.name} label={nameOf(one)}>
              {choices(one)}
            </MenuSub>
          ) : (
            <MenuItem key={one.field.name} onSelect={() => setEditing(one)}>
              {nameOf(one)}
            </MenuItem>
          ),
        )}
      </Menu>
      <FilterDialog
        of={editing}
        values={editing ? (filters[editing.field.name] ?? []) : []}
        onClose={() => setEditing(null)}
        onApply={(values) => {
          if (editing) onChange(editing.field.name, values.every((value) => value === '') ? [] : values);
          setEditing(null);
        }}
      />
    </>
  );
}

/** What a filter says, in the words of the page. */
function Told({ of: { field, relationship }, values }: { of: FilterField; values: string[] }) {
  const { t, lang, locale } = useWords();
  const resource = useResource(relationship?.to);
  const key = resource && relationship ? { [resource.key[0]!]: values[0] ?? '' } : null;
  const related = useQuery({
    queryKey: ['records', resource?.id, 'one', key],
    queryFn: ({ signal }) => api.record(resource!.id, key!, signal),
    enabled: key !== null,
  });
  if (resource) return <>{related.data ? titleOf(resource, related.data.record, lang) : '…'}</>;
  if (field.type.kind === 'enum') return <>{values.map((value) => valueName(field.type, value, lang)).join(', ')}</>;
  if (field.type.kind === 'boolean') return <>{t(values[0] === 'true' ? 'common.yes' : 'common.no')}</>;
  if (isRange(field)) {
    const [from = '', to = ''] = values.map((value) => (value && isDay(field) ? dayText(value, locale) : value));
    if (from && to) return <>{`${from} – ${to}`}</>;
    return <>{from ? `≥ ${from}` : `≤ ${to}`}</>;
  }
  return <>{values[0]}</>;
}

function FilterDialog({
  of,
  values,
  onClose,
  onApply,
}: {
  of: FilterField | null;
  values: string[];
  onClose: () => void;
  onApply: (values: string[]) => void;
}) {
  const { t, lang } = useWords();
  const { t: kit } = useKitText();
  const shown = useLingering(of);
  const [draft, setDraft] = useState<string[]>([]);
  const [last, setLast] = useState<FilterField | null>(null);
  if (of !== last) {
    setLast(of);
    if (of) setDraft(values);
  }
  if (!shown) return null;
  const { field, relationship } = shown;
  const put = (index: number, value: string) => {
    const next = isRange(field) ? [draft[0] ?? '', draft[1] ?? ''] : [''];
    next[index] = value;
    setDraft(next);
  };
  const end = (index: 0 | 1) => (
    <Field label={t(index === 0 ? 'list.from' : 'list.to')}>
      {isDay(field) ? (
        <DatePicker
          value={draft[index] ? parseISODate(draft[index]) : null}
          onChange={(day) => put(index, day ? formatISODate(day) : '')}
          clearable
          clearLabel={t('common.clear')}
          openLabel={t('form.openCalendar')}
        />
      ) : (
        <Input inputMode="decimal" value={draft[index] ?? ''} onChange={(event) => put(index, event.target.value)} />
      )}
    </Field>
  );
  const name = called(relationship ?? field, lang);
  return (
    <Dialog
      open={of !== null}
      onClose={onClose}
      size="sm"
      title={t('list.filterBy', { name })}
      closeLabel={kit('common.close')}
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        const isNumeric = isNumber(field.type) && !relationship;
        onApply(isNumeric ? draft.map((value) => (Number.isFinite(Number(value)) ? value.trim() : '')) : draft);
      }}
      footer={
        <>
          <Button onClick={onClose}>{kit('common.cancel')}</Button>
          <Button type="submit" variant="primary">
            {t('common.apply')}
          </Button>
        </>
      }
    >
      <div className={styles.form}>
        {relationship ? (
          <Field label={name}>
            <Reference to={relationship.to} name={field.name} value={draft[0] ?? ''} onChange={(key) => put(0, key)} />
          </Field>
        ) : isRange(field) ? (
          <>
            {end(0)}
            {end(1)}
          </>
        ) : (
          <Field label={t('list.contains')}>
            <Input value={draft[0] ?? ''} onChange={(event) => put(0, event.target.value)} />
          </Field>
        )}
      </div>
    </Dialog>
  );
}
