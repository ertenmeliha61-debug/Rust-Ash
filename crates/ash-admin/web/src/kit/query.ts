import { useCallback } from 'react';
import { useSearchParams } from 'react-router';

interface UrlCodec<Value> {
  read: (values: string[]) => Value;
  write: (value: Value) => string[];
}

export type UrlFields<Values> = {
  [Name in keyof Values]: { key: string; codec: UrlCodec<Values[Name]>; default: Values[Name] };
};

export const urlCodecs = {
  string: {
    read: (values: string[]) => values[0] ?? '',
    write: (value: string) => [value],
  },
  // Repeated keys preserve commas in text and the empty first bound of a range.
  list: (): UrlCodec<string[]> => ({
    read: (values) => (values.some(Boolean) ? values : []),
    write: (values) => (values.some(Boolean) ? values : []),
  }),
};

type HistoryMode = 'replace' | 'push';

function useQueryString() {
  const [params, navigate] = useSearchParams();
  const edit = useCallback(
    (change: (next: URLSearchParams) => void, history: HistoryMode) => {
      const next = new URLSearchParams(params);
      change(next);
      if (next.toString() !== params.toString()) {
        void navigate(next, { replace: history === 'replace', preventScrollReset: true });
      }
    },
    [params, navigate],
  );
  return [params, edit] as const;
}

function write<Value>(params: URLSearchParams, key: string, codec: UrlCodec<Value>, value: Value, fallback: Value) {
  const values = codec.write(value);
  const defaults = codec.write(fallback);
  params.delete(key);
  if (values.length === defaults.length && values.every((item, i) => item === defaults[i])) return;
  for (const item of values) params.append(key, item);
}

export function useUrlState<Value>(key: string, codec: UrlCodec<Value>, fallback: Value) {
  const [params, edit] = useQueryString();
  const value = params.has(key) ? codec.read(params.getAll(key)) : fallback;
  const update = useCallback(
    (next: Value, { history = 'replace' }: { history?: HistoryMode } = {}) =>
      edit((params) => write(params, key, codec, next, fallback), history),
    [edit, key, codec, fallback],
  );
  return [value, update] as const;
}

type Sort = { column: string; direction: 'asc' | 'desc' };
interface TableOptions {
  pageSize: number;
  pageSizes?: number[];
  sort?: Sort | null;
  sortColumns?: string[];
  filters?: UrlFields<Record<string, string[]>>;
}

function sortValue(sort: Sort | null): string {
  if (!sort) return '';
  return sort.direction === 'desc' ? `-${sort.column}` : sort.column;
}

function readSort(value: string | null, columns: string[], fallback: Sort | null): Sort | null {
  if (value === null) return fallback;
  // An explicit empty sort overrides the default order of the view.
  if (value === '') return null;
  const descending = value.startsWith('-');
  const column = descending ? value.slice(1) : value;
  return columns.includes(column) ? { column, direction: descending ? 'desc' : 'asc' } : fallback;
}

function positiveInteger(value: string | null): number {
  return value && /^[1-9]\d*$/.test(value) && Number.isSafeInteger(Number(value)) ? Number(value) : 0;
}

export function useTableQuery({
  pageSize: defaultSize,
  pageSizes = [defaultSize],
  sort: defaultSort = null,
  sortColumns = [],
  filters: fields = {},
}: TableOptions) {
  const [params, edit] = useQueryString();
  const requestedSize = positiveInteger(params.get('size'));
  const pageSize = pageSizes.includes(requestedSize) ? requestedSize : defaultSize;
  const requestedPage = positiveInteger(params.get('page'));
  const page = requestedPage && Number.isSafeInteger(requestedPage * pageSize) ? requestedPage : 1;
  const search = params.get('q') ?? '';
  const sort = readSort(params.get('sort'), sortColumns, defaultSort);
  const filters = Object.fromEntries<string[]>(
    Object.entries(fields).map(([name, field]) => [
      name,
      params.has(field.key) ? field.codec.read(params.getAll(field.key)) : field.default,
    ]),
  );
  const active = search !== '' || Object.values(filters).some((values) => values.length > 0);

  // Updating the result set and dropping its old position must be one history entry.
  function restart(change: (next: URLSearchParams) => void, history: HistoryMode = 'push') {
    edit((next) => {
      next.delete('page');
      next.delete('after');
      change(next);
    }, history);
  }
  function setPage(next: number) {
    if (next < 1 || !Number.isSafeInteger(next) || !Number.isSafeInteger(next * pageSize)) return;
    edit((params) => {
      params.delete('after');
      if (next === 1) params.delete('page');
      else params.set('page', String(next));
    }, 'push');
  }
  function onPageSizeChange(next: number) {
    if (!pageSizes.includes(next) || next === pageSize) return;
    restart((params) => {
      if (next === defaultSize) params.delete('size');
      else params.set('size', String(next));
    });
  }
  function onSortChange(next: Sort | null) {
    if (next && !sortColumns.includes(next.column)) return;
    restart((params) => write(params, 'sort', urlCodecs.string, sortValue(next), sortValue(defaultSort)));
  }
  function onSearchChange(next: string) {
    restart((params) => write(params, 'q', urlCodecs.string, next, ''), 'replace');
  }
  function setFilter(name: string, values: string[]) {
    const field = fields[name];
    if (!field || !Object.hasOwn(fields, name)) return;
    restart((params) => write(params, field.key, field.codec, values, field.default));
  }
  function clearFilters() {
    restart((params) => {
      params.delete('q');
      for (const field of Object.values(fields)) params.delete(field.key);
    });
  }

  return {
    params: { page, pageSize, search, sort, filters },
    active,
    setPage,
    setFilter,
    clearFilters,
    searchProps: { search, onSearchChange },
    tableProps: { sort, onSortChange },
    paginationProps: { page, pageSize, pageSizes, onPageChange: setPage, onPageSizeChange },
  };
}
