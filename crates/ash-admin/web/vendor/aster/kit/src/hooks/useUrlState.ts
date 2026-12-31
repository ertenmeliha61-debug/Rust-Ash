// State kept in the address's query string: what a page shows (a page of a
// table, its order, its search and filters) survives a reload, can be linked
// to, and comes back with the Back button.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useLocation, useNavigate } from 'react-router';

import { type SortState } from '@aster/ui';

/** How a value is written in the address, and read back. */
export interface UrlCodec<T> {
  /** The value a param says; `undefined` when it says nothing this codec reads (the default is used). */
  parse(raw: string): T | undefined;
  format(value: T): string;
}

/** A value kept in the address: how it is written, and what it is when the address says nothing. */
export interface UrlField<T> {
  codec: UrlCodec<T>;
  /** Never written: a param that would say it is taken out of the address. */
  default: T;
  /** The param's name (default: the field's own). */
  key?: string;
}

/** Fields by name, each with the type of its value. */
export type UrlFields<V> = { [K in keyof V]: UrlField<V[K]> };

/** How a change enters the browser's history: a new entry (Back returns), or in place of the current one. */
export type UrlHistory = 'push' | 'replace';

export interface UrlSetOptions {
  /** Default: what the hook was given, else `replace`. */
  history?: UrlHistory;
}

const string: UrlCodec<string> = {
  parse: (raw) => raw,
  format: (value) => value,
};

const boolean: UrlCodec<boolean> = {
  parse: (raw) => (raw === 'true' || raw === '1' ? true : raw === 'false' || raw === '0' ? false : undefined),
  format: (value) => (value ? 'true' : 'false'),
};

/** A number; with `integer`, whole ones only; outside `min`…`max`, the default. */
function number(options: { integer?: boolean; min?: number; max?: number } = {}): UrlCodec<number> {
  const { integer = false, min = -Infinity, max = Infinity } = options;
  return {
    parse: (raw) => {
      if (raw.trim() === '') return undefined;
      const n = Number(raw);
      if (!Number.isFinite(n) || (integer && !Number.isInteger(n)) || n < min || n > max) return undefined;
      return n;
    },
    format: (value) => String(value),
  };
}

/** One of a few words; any other is the default. */
function enumOf<const T extends string>(values: readonly T[]): UrlCodec<T> {
  return {
    parse: (raw) => values.find((v) => v === raw),
    format: (value) => value,
  };
}

/**
 * A list, its items joined by commas (`team=shop,ops`); an item that holds a
 * comma has it escaped. An item the item codec does not read is left out.
 */
function list<T = string>(item?: UrlCodec<T>): UrlCodec<T[]> {
  const of = (item ?? string) as UrlCodec<T>;
  return {
    parse: (raw) => {
      if (raw === '') return [];
      const out: T[] = [];
      for (const part of raw.split(',')) {
        const value = of.parse(part.replaceAll('%2C', ',').replaceAll('%25', '%'));
        if (value !== undefined) out.push(value);
      }
      return out;
    },
    format: (values) =>
      values.map((v) => of.format(v).replaceAll('%', '%25').replaceAll(',', '%2C')).join(','),
  };
}

/**
 * A table's order as `column.direction` (`created.desc`), or nothing; with
 * `columns`, only those columns are read.
 */
function sort(columns?: readonly string[]): UrlCodec<SortState | null> {
  return {
    parse: (raw) => {
      if (raw === '') return null;
      const dot = raw.lastIndexOf('.');
      const column = dot > 0 ? raw.slice(0, dot) : raw;
      const way = dot > 0 ? raw.slice(dot + 1) : 'asc';
      if (way !== 'asc' && way !== 'desc') return undefined;
      if (columns && !columns.includes(column)) return undefined;
      return { column, direction: way };
    },
    format: (value) => (value ? `${value.column}.${value.direction}` : ''),
  };
}

/** The codecs: define the ones a page uses once, outside its component. */
export const urlCodecs = { string, boolean, number, enumOf, list, sort };

/**
 * What has been asked of the address but may not have reached it yet: two
 * changes in one event (a search and the page it resets, two tables on one
 * page) each start from the one before, not from the address as it was.
 */
let pending: { key: string; search: string } | null = null;

/** Keeps a value's identity while the text it was read from stays the same. */
function useStable<T>(value: T, signature: string): T {
  const [held, setHeld] = useState({ signature, value });
  if (held.signature !== signature) {
    setHeld({ signature, value });
    return value;
  }
  return held.value;
}

function read<V>(
  fields: UrlFields<V>,
  params: URLSearchParams,
  prefix: string,
): { values: V; signature: string } {
  const values = {} as V;
  const parts: string[] = [];
  for (const name of Object.keys(fields) as (keyof V)[]) {
    const field = fields[name];
    const key = prefix + (field.key ?? String(name));
    const raw = params.get(key);
    const parsed = raw === null ? undefined : field.codec.parse(raw);
    values[name] = parsed === undefined ? field.default : parsed;
    parts.push(`${key}=${field.codec.format(values[name])}`);
  }
  return { values, signature: parts.join('&') };
}

export interface UrlParamsOptions {
  /** Put before every param's name, so that two tables on one page keep apart: `'audit.'`. */
  prefix?: string;
  /** How changes enter history unless a change says otherwise (default `replace`). */
  history?: UrlHistory;
}

/**
 * Several values kept in the query string, read and written together. Other
 * params and the hash are left as they are; a value equal to its default is
 * taken out of the address. Values keep their identity while the address
 * says the same, so they can be dependencies of effects and queries.
 *
 * ```ts
 * const FIELDS = { view: { codec: urlCodecs.enumOf(['table', 'cards']), default: 'table' } };
 * const [{ view }, set] = useUrlParams(FIELDS);
 * set({ view: 'cards' });
 * ```
 */
export function useUrlParams<V extends object>(
  fields: UrlFields<V>,
  options: UrlParamsOptions = {},
): [V, (patch: Partial<V>, options?: UrlSetOptions) => void] {
  const { prefix = '', history = 'replace' } = options;
  const location = useLocation();
  const navigate = useNavigate();
  // What this hook last asked for, shown at once: the router may take a
  // while to bring the address (a navigation renders the whole page).
  const [ahead, setAhead] = useState<{ key: string; search: string } | null>(null);
  // once the address has moved on (to what was asked, or Back), it is what shows
  if (ahead && ahead.key !== location.key) setAhead(null);
  const shown = ahead && ahead.key === location.key ? ahead.search : location.search;
  const params = useMemo(() => new URLSearchParams(shown), [shown]);
  const { values: now, signature } = read(fields, params, prefix);
  const values = useStable(now, signature);

  // what the setter reads when it is called: the latest of everything
  const latest = useRef({ location, fields, prefix, history, navigate });
  useLayoutEffect(() => {
    latest.current = { location, fields, prefix, history, navigate };
  });
  useLayoutEffect(() => {
    if (pending && pending.key !== location.key) pending = null;
  }, [location.key]);

  const set = useCallback((patch: Partial<V>, opts?: UrlSetOptions) => {
    const { location: at, fields: all, prefix: pre, history: way, navigate: go } = latest.current;
    const base = pending && pending.key === at.key ? pending.search : at.search;
    const next = new URLSearchParams(base);
    for (const name of Object.keys(patch) as (keyof V)[]) {
      const field = all[name];
      const value = patch[name];
      if (!field || value === undefined) continue;
      const key = pre + (field.key ?? String(name));
      const text = field.codec.format(value as V[keyof V]);
      if (text === field.codec.format(field.default)) next.delete(key);
      else next.set(key, text);
    }
    // commas are safe in a query, and a list reads better with them
    const query = next.toString().replaceAll('%2C', ',');
    const search = query ? `?${query}` : '';
    if (search === base) return;
    pending = { key: at.key, search };
    setAhead({ key: at.key, search });
    const replace = (opts?.history ?? way) === 'replace';
    void go(
      { pathname: at.pathname, search, hash: at.hash },
      { replace, preventScrollReset: true, state: replace ? at.state : undefined },
    );
  }, []);

  return [values, set];
}

/**
 * One value kept in the query string, as `useState` keeps one in memory.
 * The setter takes a value or a function of the latest one.
 *
 * ```ts
 * const [tab, setTab] = useUrlState('tab', urlCodecs.enumOf(['spec', 'logs']), 'spec');
 * ```
 */
export function useUrlState<T>(
  key: string,
  codec: UrlCodec<T>,
  defaultValue: T,
  options: UrlSetOptions = {},
): [T, (next: T | ((prev: T) => T), options?: UrlSetOptions) => void] {
  const fields = { value: { codec, default: defaultValue, key } } as UrlFields<{ value: T }>;
  const [values, setValues] = useUrlParams(fields, { history: options.history });
  const location = useLocation();
  const latest = useRef({ location, codec, defaultValue, key });
  useLayoutEffect(() => {
    latest.current = { location, codec, defaultValue, key };
  });
  const setValue = useCallback(
    (next: T | ((prev: T) => T), opts?: UrlSetOptions) => {
      let value: T;
      if (typeof next === 'function') {
        // from the latest value asked for, which may not be in the address yet
        const { location: at, codec: c, defaultValue: d, key: k } = latest.current;
        const base = pending && pending.key === at.key ? pending.search : at.search;
        const raw = new URLSearchParams(base).get(k);
        const prev = raw === null ? d : (c.parse(raw) ?? d);
        value = (next as (prev: T) => T)(prev);
      } else value = next;
      setValues({ value }, opts);
    },
    [setValues],
  );
  return [values.value, setValue];
}

// ---------------------------------------------------------------------------
// A table whose rows a server sorts, filters and pages.

export interface TableQueryOptions<F extends object> {
  /** Put before every param's name, so that two tables on one page keep apart: `'st.'`. */
  prefix?: string;
  /** Rows per page when the address names none (default 20). */
  pageSize?: number;
  /** The page sizes the address may name; any other is `pageSize`. */
  pageSizes?: readonly number[];
  /** The order when the address names none (default: none). */
  sort?: SortState | null;
  /** The columns the address may order by; any other is the default order. */
  sortColumns?: readonly string[];
  /** The filters by name, each written as its codec says and left out at its default. */
  filters?: UrlFields<F>;
  /** How long typing rests before the search reaches the address, in milliseconds (default 300). */
  debounce?: number;
  /** How a new page enters history (default `push`: Back returns to the page before). Everything else replaces. */
  pageHistory?: UrlHistory;
}

/** What to ask the server for: stable while the address says the same, so a query key. */
export interface TableQueryParams<F> {
  /** One-based. */
  page: number;
  pageSize: number;
  sort: SortState | null;
  /** The search as it is in the address: what typing settled on. */
  search: string;
  filters: F;
}

export interface TableQuery<F> extends TableQueryParams<F> {
  params: TableQueryParams<F>;
  /** What the search field shows: ahead of `search` while typing. */
  searchInput: string;
  /** Whether a search or a filter is in force (not their defaults). */
  active: boolean;
  setPage: (page: number) => void;
  setPageSize: (size: number) => void;
  /** A new order; back to the first page. */
  setSort: (sort: SortState | null) => void;
  /** Shows the text at once; it reaches the address (back to the first page) once typing rests. Empty: at once. */
  setSearch: (text: string) => void;
  /** One filter; back to the first page. */
  setFilter: <K extends keyof F>(name: K, value: F[K]) => void;
  /** Several filters; back to the first page. */
  setFilters: (patch: Partial<F>) => void;
  /** The search and every filter back to their defaults; back to the first page. */
  clearFilters: () => void;
  /** Everything back to its default: search, filters, order, page, page size. */
  reset: () => void;
  /** Spread on `DataTable`: the order, controlled, done by the server. */
  tableProps: {
    sort: SortState | null;
    onSortChange: (sort: SortState | null) => void;
    manualSort: true;
  };
  /** Spread on `Pagination` (with `total`): the page zero-based, as it counts. */
  paginationProps: {
    page: number;
    pageSize: number;
    onPageChange: (page: number) => void;
    onPageSizeChange: (size: number) => void;
    pageSizes?: readonly number[];
  };
  /** Spread on `FilterBar` (or a `SearchInput`'s value and handler). */
  searchProps: { search: string; onSearchChange: (text: string) => void };
}

type CoreValues = {
  page: number;
  size: number;
  sort: SortState | null;
  q: string;
};

const NO_FILTERS = {};

/**
 * The state of a table whose rows come from a server a page at a time: the
 * page, its size, the order, a search (written to the address once typing
 * rests) and filters, all in the query string (`?st.page=3&st.sort=created.desc
 * &st.q=checkout&st.state=failed`). A new order, search or filter goes back to
 * the first page. `params` is what to ask the server for, and a query key.
 *
 * ```tsx
 * const query = useTableQuery({ prefix: 'st.', sort: { column: 'at', direction: 'desc' }, filters: FILTERS });
 * const page = useQuery({ queryKey: ['releases', query.params], queryFn: () => listReleases(query.params) });
 * <FilterBar {...query.searchProps} />
 * <DataTable {...query.tableProps} rows={page.data?.rows ?? []} … />
 * <Pagination {...query.paginationProps} total={page.data?.total ?? 0} />
 * ```
 */
export function useTableQuery<F extends object = Record<string, never>>(
  options: TableQueryOptions<F> = {},
): TableQuery<F> {
  const {
    prefix = '',
    pageSize: defaultSize = 20,
    pageSizes,
    sort: defaultSort = null,
    sortColumns,
    filters: filterFields = NO_FILTERS as UrlFields<F>,
    debounce = 300,
    pageHistory = 'push',
  } = options;

  const core: UrlFields<CoreValues> = {
    page: { codec: urlCodecs.number({ integer: true, min: 1 }), default: 1 },
    size: {
      codec: pageSizes
        ? { parse: (raw) => pageSizes.find((s) => String(s) === raw), format: String }
        : urlCodecs.number({ integer: true, min: 1, max: 1000 }),
      default: defaultSize,
    },
    sort: { codec: urlCodecs.sort(sortColumns), default: defaultSort },
    q: { codec: urlCodecs.string, default: '' },
  };
  const [state, setCore] = useUrlParams(core, { prefix });
  const [filters, setFilterValues] = useUrlParams(filterFields, { prefix });

  // The search field runs ahead of the address while typing; once typing
  // rests the text is written, and the field follows the address again.
  const [draft, setDraft] = useState<{ text: string; waiting: boolean } | null>(null);
  const [seen, setSeen] = useState(state.q);
  if (seen !== state.q) {
    setSeen(state.q);
    if (draft && !draft.waiting) setDraft(null);
  }
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const searchNow = useRef(state.q);
  useLayoutEffect(() => {
    searchNow.current = state.q;
  });
  useEffect(() => () => clearTimeout(timer.current), []);

  const firstPage = { page: 1 };
  const writeSearch = useCallback(
    (text: string) => {
      if (text === searchNow.current) {
        setDraft(null);
        return;
      }
      setDraft({ text, waiting: false });
      setCore({ q: text, page: 1 });
    },
    [setCore],
  );
  const setSearch = useCallback(
    (text: string) => {
      clearTimeout(timer.current);
      if (text === '' || debounce <= 0) {
        writeSearch(text);
        return;
      }
      setDraft({ text, waiting: true });
      timer.current = setTimeout(() => writeSearch(text), debounce);
    },
    [debounce, writeSearch],
  );

  const setPage = (page: number) => setCore({ page }, { history: pageHistory });
  const setPageSize = (size: number) => setCore({ size });
  const setSort = (sort: SortState | null) => setCore({ sort, ...firstPage });
  const setFilters = (patch: Partial<F>) => {
    setFilterValues(patch);
    setCore(firstPage);
  };
  const clearFilters = () => {
    clearTimeout(timer.current);
    // the field empties at once; it follows the address again once that has
    setDraft(searchNow.current === '' ? null : { text: '', waiting: false });
    const defaults = {} as Partial<F>;
    for (const name of Object.keys(filterFields) as (keyof F)[]) defaults[name] = filterFields[name].default;
    setFilterValues(defaults);
    setCore({ q: '', ...firstPage });
  };
  const reset = () => {
    clearFilters();
    setCore({ page: 1, size: defaultSize, sort: defaultSort, q: '' });
  };

  const params = useMemo(
    () => ({ page: state.page, pageSize: state.size, sort: state.sort, search: state.q, filters }),
    [state.page, state.size, state.sort, state.q, filters],
  );
  const searchInput = draft?.text ?? state.q;
  let active = state.q !== '';
  for (const name of Object.keys(filterFields) as (keyof F)[]) {
    const field = filterFields[name];
    if (field.codec.format(filters[name]) !== field.codec.format(field.default)) active = true;
  }

  return {
    ...params,
    params,
    searchInput,
    active,
    setPage,
    setPageSize,
    setSort,
    setSearch,
    setFilter: (name, value) => setFilters({ [name]: value } as unknown as Partial<F>),
    setFilters,
    clearFilters,
    reset,
    tableProps: { sort: state.sort, onSortChange: setSort, manualSort: true },
    paginationProps: {
      page: state.page - 1,
      pageSize: state.size,
      onPageChange: (page) => setPage(page + 1),
      onPageSizeChange: setPageSize,
      ...(pageSizes ? { pageSizes } : null),
    },
    searchProps: { search: searchInput, onSearchChange: setSearch },
  };
}
