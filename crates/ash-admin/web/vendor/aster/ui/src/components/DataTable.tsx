import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ChevronDown,
  ChevronRight,
  ChevronsUpDown,
  Columns3,
  EyeOff,
  X,
} from 'lucide-react';
import {
  type CSSProperties,
  type FocusEvent,
  Fragment,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';

import { cx } from '../utils/cx';
import { type Tone } from '../utils/tone';
import { EXIT_MS } from '../utils/useLingering';
import styles from './DataTable.module.css';
import { Skeleton } from './Feedback';
import { Menu, MenuItem, MenuLabel, MenuSeparator } from './Menu';
import { Spinner } from './Spinner';
import { VisuallyHidden } from './Text';
import { Checkbox } from './Toggle';

export interface Column<T> {
  /** Identifies the column: its key, and what `sort.column` names. */
  id: string;
  header: ReactNode;
  cell: (row: T, index: number) => ReactNode;
  align?: 'start' | 'center' | 'end';
  /** Figures: monospaced, aligned, never wrapped. */
  numeric?: boolean;
  nowrap?: boolean;
  /** A CSS width for the column, e.g. `'1%'` to hug its content. */
  width?: string;
  /**
   * Long text (an image, a reason, a detail): the column takes the width the
   * others leave, and its text ends in an ellipsis instead of widening the
   * table. Give the full text with `cellTitle`. Cells should be inline text.
   */
  truncate?: boolean;
  /** The full text of a cell, shown on hover: for `truncate` columns. */
  cellTitle?: (row: T) => string | undefined;
  /** With a column menu: whether the column may be hidden (default: all but the first). */
  hideable?: boolean;
  /** The column's name in the column menu, where the header is not text. */
  title?: string;
  /**
   * The unit every cell of the column shares (`ms`, `GiB`, `%`), said once
   * after the header, small: the cells then carry bare figures.
   */
  unit?: ReactNode;
  /** What to order rows by; a column without it is not sortable. */
  sortValue?: (row: T) => string | number;
  /**
   * Whether the column can be sorted. With `manualSort`, `true` makes a
   * column without `sortValue` sortable (the server orders by it); `false`
   * turns sorting off for a column that has one.
   */
  sortable?: boolean;
  /** Whether the column can be moved (default: what `reorderableColumns` says). */
  reorderable?: boolean;
  /**
   * Keeps the column in view while the others scroll sideways: at the table's
   * start (the checkboxes and chevrons then stay with it) or at its end.
   * Pinned columns are laid out at their edge, whatever their place in
   * `columns`. Their ground is the table's (`--table-head-bg`, as for a
   * sticky header).
   */
  pin?: 'start' | 'end';
  /** Whether the column's edge can be dragged (default: what `resizableColumns` says). */
  resizable?: boolean;
  /** The narrowest a resized column gets, in pixels (default 64). */
  minWidth?: number;
  /** The widest a resized column gets, in pixels (default: no limit). */
  maxWidth?: number;
  className?: string;
}

export interface SortState {
  column: string;
  direction: 'asc' | 'desc';
}

/** The words of the column menu (the library has none of its own). */
export interface ColumnMenuLabels {
  sortAscending: string;
  sortDescending: string;
  clearSort: string;
  hideColumn: string;
  /** The header of the menu that shows hidden columns again. */
  hiddenColumns: string;
  showAll: string;
  /** Moves the column one place towards the start, with `reorderableColumns` (default "Move left"). */
  moveLeft?: string;
  /** Moves the column one place towards the end (default "Move right"). */
  moveRight?: string;
}

export interface DataTableProps<T> {
  columns: readonly Column<T>[];
  rows: readonly T[];
  /** A stable identity per row; it is also the row's `data-key`. */
  rowKey: (row: T) => string;
  /** What to say when there are no rows. */
  empty?: ReactNode;
  density?: 'comfortable' | 'compact';
  /** Shows placeholder rows instead of `rows` (the first load). */
  loading?: boolean;
  /**
   * Loading again: keeps the rows in place, dimmed, with a spinner over
   * them, until the new ones arrive (a refresh, a new page, a new filter).
   */
  refreshing?: boolean;
  /** Said beside the spinner while `refreshing`. */
  refreshingLabel?: string;
  /**
   * Keeps the header in view while the rows scroll under it. The table
   * scrolls within itself for this: give it a `maxHeight`.
   */
  stickyHeader?: boolean;
  /** The table's rows scroll beyond this height (a CSS length, or pixels). */
  maxHeight?: number | string;
  /**
   * Rows that open: what a row shows under itself when it is open. Adds a
   * column of chevrons (after the checkboxes) that open and close rows.
   */
  renderExpanded?: (row: T) => ReactNode;
  /** Which rows may open (default: all). */
  rowExpandable?: (row: T) => boolean;
  /** The open rows' keys (controlled). */
  expanded?: ReadonlySet<string>;
  /** The rows open at first (uncontrolled). */
  defaultExpanded?: Iterable<string>;
  onExpandedChange?: (keys: Set<string>) => void;
  /** At most one row open: opening one closes the other. */
  singleExpand?: boolean;
  /** The chevron's accessible name, per row. */
  expandLabel?: (row: T) => string;
  /** The name of the chevrons' column, for screen readers. */
  expandColumnLabel?: string;
  /** The order to start with; headers of sortable columns change it. */
  defaultSort?: SortState;
  /**
   * The order (controlled): which column and which way, or `null` for the
   * rows as given. Without it the table keeps its own, from `defaultSort`.
   */
  sort?: SortState | null;
  /** A header or the column menu asked for another order (`null`: the rows as given). */
  onSortChange?: (sort: SortState | null) => void;
  /**
   * The rows come in order, sorted elsewhere (by the server, page by page):
   * the headers say which column and which way and ask for another order,
   * but the table never reorders the rows. A column without `sortValue`
   * takes part with `sortable: true`.
   */
  manualSort?: boolean;
  /**
   * The columns' order (controlled), by id. Columns it does not name follow,
   * in their order in `columns`; pinned ones stay at their edge whatever it
   * says.
   */
  columnOrder?: readonly string[];
  /** The order of the columns to start with (uncontrolled). */
  defaultColumnOrder?: readonly string[];
  /** A column was moved: every column's id in the new order, hidden ones too. */
  onColumnOrderChange?: (order: string[]) => void;
  /**
   * Headers can be carried to another place with a mouse or a pen, and the
   * column menu moves a column left or right (for the keys, and on touch). A
   * column moves among those pinned the same way as itself; one with
   * `reorderable: false` stays, and nothing is carried past it.
   */
  reorderableColumns?: boolean;
  /**
   * The hidden columns' ids (controlled): what the column menu, a
   * `ColumnChooser` or a page's own switches hide.
   */
  hiddenColumns?: ReadonlySet<string>;
  /** The columns hidden at first (uncontrolled). */
  defaultHiddenColumns?: Iterable<string>;
  onHiddenColumnsChange?: (ids: Set<string>) => void;
  /** Selection: the selected keys and what changes them. Adds a checkbox column. */
  selected?: ReadonlySet<string>;
  onSelectedChange?: (keys: Set<string>) => void;
  selectLabel?: (row: T) => string;
  selectAllLabel?: string;
  onRowClick?: (row: T) => void;
  /** A menu on every header: sort either way, hide the column. */
  columnMenu?: ColumnMenuLabels;
  /** Dims a row: something over, cancelled, superseded. */
  rowTone?: (row: T) => 'muted' | undefined;
  /**
   * What can be done with a row: small buttons, a menu. Adds a last column
   * that hugs them and stays at the table's end while the rest scrolls
   * sideways (but on a phone: `pinRowActions`). A click in it is never a
   * click on the row.
   */
  rowActions?: (row: T) => ReactNode;
  /** The name of the actions' column, for screen readers. */
  rowActionsLabel?: string;
  /**
   * Where the row actions stay while the table scrolls sideways. `wide`
   * (default): at the table's end, except on a phone (640px wide or less),
   * where they take a place of their own at the end of the row and scroll
   * with it rather than cover the cells beside them. `always`: at the end
   * at every width; `never`: in the row at every width.
   */
  pinRowActions?: 'wide' | 'always' | 'never';
  /**
   * `hover`: the actions show when the row is pointed at, holds the focus or
   * has a menu open (and always where there is no pointer to hover with).
   */
  revealRowActions?: 'always' | 'hover';
  /**
   * Every column's edge can be dragged (a column opts out with `resizable:
   * false`). The handle takes the focus too: arrows resize (Shift: in bigger
   * steps), Home is the narrowest, Enter or a double click gives the column
   * its own width back.
   */
  resizableColumns?: boolean;
  /** The resized columns' widths in pixels, by column id (controlled: keep them to persist them). */
  columnWidths?: ColumnWidths;
  /** The widths to start with (uncontrolled). */
  defaultColumnWidths?: ColumnWidths;
  /** Called as a column is resized, and when its width is reset (its id is then gone). */
  onColumnWidthsChange?: (widths: Record<string, number>) => void;
  /** A resize handle's accessible name, from its column's. */
  resizeLabel?: (column: string) => string;
  /**
   * Rows under a header per group: the key of a row's group. Groups come in
   * the order their first rows are given (or `groupOrder`); sorting orders the
   * rows within each group.
   */
  groupBy?: (row: T) => string;
  /** A group's title, from its key and its rows (default: the key). The count follows it. */
  groupHeader?: (key: string, rows: readonly T[]) => ReactNode;
  /** The groups' order: their keys (others follow as they come), or a comparison. */
  groupOrder?: readonly string[] | ((a: string, b: string) => number);
  /** Whether a group folds away under its header (default: yes). */
  collapsibleGroups?: boolean;
  /** The folded groups' keys (controlled). */
  collapsedGroups?: ReadonlySet<string>;
  /** The groups folded at first (uncontrolled). */
  defaultCollapsedGroups?: Iterable<string>;
  onCollapsedGroupsChange?: (keys: Set<string>) => void;
  /** The accessible name of a group's checkbox, which selects its rows (default: the key). */
  groupSelectLabel?: (key: string) => string;
  /**
   * Rows inside rows: a row's children, shown under it and indented in the
   * first column behind a chevron (arrow right opens it, arrow left shuts
   * it). Sorting orders each level by itself. A parent's checkbox selects
   * that row only, not its children; the header's selects every row of every
   * level.
   */
  getSubRows?: (row: T) => readonly T[] | undefined;
  /** The keys of the rows whose children show (controlled). */
  expandedTree?: ReadonlySet<string>;
  /** The rows whose children show at first (uncontrolled). */
  defaultExpandedTree?: Iterable<string>;
  onExpandedTreeChange?: (keys: Set<string>) => void;
  /** The accessible name of the chevron before a row with children (default: the row's key). */
  subRowsLabel?: (row: T) => string;
  /**
   * A last row of totals: what stands under each column, by column id, worked
   * out from the rows as given. It stays at the bottom when the header stays
   * at the top.
   */
  summary?: (rows: readonly T[]) => Partial<Record<string, ReactNode>>;
  /** Tints every other row: for wide rows of figures the eye has to follow. */
  striped?: boolean;
  /** Hairlines between the columns. */
  lined?: boolean;
  /** A thin mark at the start of a row, in the tone of its state. Colour alone says nothing: give `rowMarkLabel` too. */
  rowMark?: (row: T) => Tone | undefined;
  /** What a row's mark means, for screen readers. */
  rowMarkLabel?: (row: T) => string | undefined;
  /** Shown in place of the rows when they could not be loaded: what failed, and a way to try again. */
  error?: ReactNode;
  /**
   * Only the rows in view, and `overscan` more beyond either edge, are in the
   * document: for thousands of rows. The table scrolls within itself (its
   * `maxHeight`, 480px unless given) under a header that stays; its cells
   * keep to one line, and its columns keep the widths they take with the
   * first rows drawn (or their `width`), what does not fit ending in an
   * ellipsis. Selection, row actions, pinned and resized columns, rows that
   * open, groups and trees work as without it; a row holding the focus stays
   * in the document while it is scrolled away, and Page Up, Page Down, Home
   * and End scroll.
   */
  virtual?: boolean;
  /**
   * With `virtual`: how tall a row is, in pixels (default: the density's, 52
   * or 40); rows are drawn at least that tall. A taller one (an open row's
   * detail) is measured once drawn, and those below it make room.
   */
  rowHeight?: number;
  /** With `virtual`: how many rows beyond each edge of the view are drawn (default 8). */
  overscan?: number;
  /** What the table lists, for screen readers. */
  label?: string;
  className?: string;
}

/** The widths of resized columns in pixels, by column id. */
export type ColumnWidths = Readonly<Record<string, number>>;

/** A row as it is shown: with its place in the tree, where there is one. */
interface Entry<T> {
  row: T;
  key: string;
  level: number;
  parent: string | undefined;
  /** It has children; `open` when they show. */
  branch: boolean;
  open: boolean;
}

/** The rows under one group header (or all of them, without groups). */
interface Band<T> {
  group: string | undefined;
  /** The group's rows, as `groupHeader` gets them. */
  rows: readonly T[];
  /** Every key in it, at every level, shown or not. */
  keys: string[];
  /** What shows, top to bottom. */
  entries: Entry<T>[];
  /** How many rows show above it. */
  start: number;
}

/** Where a pinned cell sticks: its side, its offset (a custom property the table keeps), whether it casts the edge. */
interface Pin {
  side: 'start' | 'end';
  edge: true | undefined;
  offset: string;
}

/** What a virtual table draws, top to bottom: a group's header, or a row with its detail. */
type Item<T> =
  | { kind: 'group'; id: string; band: Band<T>; at: number }
  | { kind: 'row'; id: string; entry: Entry<T>; index: number; stripe: boolean; last: boolean };

/** Where a row of a virtual table is: its item, and its place among all the table's rows (for screen readers). */
interface Slot {
  vi: number;
  row: number;
  /** The last row of its group (one body holds every group of a virtual table). */
  last?: boolean;
}

/** How tall a virtual table is unless it says otherwise, and a detail before it is measured. */
const VIRTUAL_HEIGHT = 480;
const DETAIL_GUESS = 120;

/** Below this width row actions are not pinned unless asked to be (the library's phone break). */
const PHONE = '(max-width: 640px)';
const hasMedia = () => typeof window !== 'undefined' && typeof window.matchMedia === 'function';
function onPhoneChange(change: () => void): () => void {
  if (!hasMedia()) return () => undefined;
  const query = window.matchMedia(PHONE);
  query.addEventListener?.('change', change);
  return () => query.removeEventListener?.('change', change);
}
const onPhone = () => hasMedia() && window.matchMedia(PHONE).matches;
const offPhone = () => false;

/** The narrowest a resized column gets unless it says otherwise. */
const MIN_WIDTH = 64;

/** What takes keys of its own inside a virtual table: Page Up, Home and the rest are theirs there. */
const FIELDS =
  'input:not([type="checkbox"]):not([type="radio"]), textarea, select, [contenteditable], [role="separator"], [role="slider"], [role="combobox"], [role="spinbutton"]';

/** Controls inside a band that is itself clickable: a click on one is not a click on the band. */
const CONTROLS = 'a, button, input, select, textarea, label, [role="button"], [role="menuitem"]';

const clamp = (n: number, min: number, max: number) => Math.min(max, Math.max(min, n));

/**
 * Reads the header's cells as they are laid out and writes on the table
 * where each pinned column sticks (`--_pin-s0`, `--_pin-s1`… from the start,
 * `--_pin-e0`… from the end) and, on each resize handle, the width it stands
 * for.
 */
function placeColumns(table: HTMLTableElement): void {
  const cells = Array.from(table.tHead?.rows[0]?.cells ?? []);
  const widths = cells.map((cell) => cell.getBoundingClientRect().width);
  // only what changed is written: a write makes the whole table's style be worked out again
  const put = (name: string, value: string) => {
    if (table.style.getPropertyValue(name) !== value) table.style.setProperty(name, value);
  };
  let at = 0;
  let n = 0;
  cells.forEach((cell, i) => {
    const width = widths[i] ?? 0;
    const handle = cell.querySelector('[role="separator"]');
    const now = String(Math.round(width));
    if (handle && handle.getAttribute('aria-valuenow') !== now) handle.setAttribute('aria-valuenow', now);
    if (cell.dataset.pin !== 'start') return;
    put(`--_pin-s${n++}`, `${at}px`);
    at += width;
  });
  at = 0;
  n = 0;
  for (let i = cells.length - 1; i >= 0; i--) {
    if (cells[i]?.dataset.pin !== 'end') continue;
    put(`--_pin-e${n++}`, `${at}px`);
    at += widths[i] ?? 0;
  }
}

/** Marks the table while something is scrolled out of view at either side: pinned columns draw their edge then. */
function markScrolled(wrap: HTMLElement, table: HTMLTableElement): void {
  const hidden = wrap.scrollWidth - wrap.clientWidth;
  const at = Math.abs(wrap.scrollLeft);
  // as above, only a change is written
  const mark = (key: 'scrolledStart' | 'scrolledEnd', on: boolean) => {
    if (on && table.dataset[key] !== 'true') table.dataset[key] = 'true';
    else if (!on && key in table.dataset) delete table.dataset[key];
  };
  mark('scrolledStart', at > 0.5);
  mark('scrolledEnd', at < hidden - 0.5);
}

function compare(a: string | number, b: string | number): number {
  if (typeof a === 'number' && typeof b === 'number') return a - b;
  return String(a).localeCompare(String(b), undefined, { numeric: true, sensitivity: 'base' });
}

/**
 * Columns in the order the ids say: those named first, in that order, then
 * the others in theirs. Unknown ids are passed over. (What `columnOrder`
 * does to the table, and what `ColumnChooser` lists.)
 */
export function arrangeColumns<C extends { id: string }>(
  columns: readonly C[],
  order: readonly string[] | undefined,
): readonly C[] {
  if (!order || order.length === 0) return columns;
  const rank = new Map(order.map((id, i) => [id, i]));
  const named = columns.filter((c) => rank.has(c.id));
  named.sort((a, b) => (rank.get(a.id) ?? 0) - (rank.get(b.id) ?? 0));
  return [...named, ...columns.filter((c) => !rank.has(c.id))];
}

/** How far a mouse travels before a press on a header becomes carrying it, in pixels. */
const CARRY_THRESHOLD = 4;
/** How near the table's side the carried header makes it scroll, and how fast at the very side (per frame). */
const CARRY_EDGE = 40;
const CARRY_SPEED = 14;

/** A header pressed, and once it has moved far enough, carried. Places are within the scrolled content. */
interface Carry {
  id: string;
  pointerId: number;
  x: number;
  th: HTMLElement;
  lifted: boolean;
  /** The columns it moves among, as laid out when it was lifted. */
  run: { id: string; left: number; width: number }[];
  from: number;
  /** Where it would land: its place among the others of `run`. */
  to: number;
  /** Where in the header it was taken hold of. */
  grab: number;
  clientX: number;
  frame: number;
  stop: () => void;
}

/** Where a point of the viewport is in a scroller's content, across. */
function contentX(wrap: HTMLElement, clientX: number): number {
  return clientX - wrap.getBoundingClientRect().left - wrap.clientLeft + wrap.scrollLeft;
}

/** The press that ended in a drop is not a click on the header (its sort, its menu). */
function swallowClick(): void {
  const stop = (e: Event) => {
    e.preventDefault();
    e.stopPropagation();
  };
  document.addEventListener('click', stop, { capture: true, once: true });
  setTimeout(() => document.removeEventListener('click', stop, { capture: true }), 0);
}

/** Rows of the same kind of thing, to scan, order, and pick from. */
export function DataTable<T>({
  columns,
  rows,
  rowKey,
  empty,
  density = 'comfortable',
  loading = false,
  refreshing = false,
  refreshingLabel = 'Refreshing',
  stickyHeader = false,
  maxHeight,
  renderExpanded,
  rowExpandable,
  expanded,
  defaultExpanded,
  onExpandedChange,
  singleExpand = false,
  expandLabel,
  expandColumnLabel = 'Details',
  defaultSort,
  sort: sortProp,
  onSortChange,
  manualSort = false,
  columnOrder,
  defaultColumnOrder,
  onColumnOrderChange,
  reorderableColumns = false,
  hiddenColumns: hiddenProp,
  defaultHiddenColumns,
  onHiddenColumnsChange,
  selected,
  onSelectedChange,
  selectLabel,
  selectAllLabel = 'Select all',
  onRowClick,
  columnMenu,
  rowTone,
  rowActions,
  rowActionsLabel = 'Actions',
  pinRowActions = 'wide',
  revealRowActions = 'always',
  resizableColumns = false,
  columnWidths,
  defaultColumnWidths,
  onColumnWidthsChange,
  resizeLabel = (column) => `Resize ${column}`,
  groupBy,
  groupHeader,
  groupOrder,
  collapsibleGroups = true,
  collapsedGroups,
  defaultCollapsedGroups,
  onCollapsedGroupsChange,
  groupSelectLabel,
  getSubRows,
  expandedTree,
  defaultExpandedTree,
  onExpandedTreeChange,
  subRowsLabel,
  summary,
  striped = false,
  lined = false,
  rowMark,
  rowMarkLabel,
  error,
  virtual = false,
  rowHeight,
  overscan = 8,
  label,
  className,
}: DataTableProps<T>) {
  // the order, the hidden columns, the columns' order: as told (controlled) or our own
  const [ownSort, setOwnSort] = useState<SortState | undefined>(defaultSort);
  const sort = sortProp === undefined ? ownSort : (sortProp ?? undefined);
  const setSort = (next: SortState | undefined) => {
    if (sortProp === undefined) setOwnSort(next);
    onSortChange?.(next ?? null);
  };
  const [ownHidden, setOwnHidden] = useState<ReadonlySet<string>>(() => new Set(defaultHiddenColumns ?? []));
  const hidden = hiddenProp ?? ownHidden;
  const setHidden = (next: Set<string>) => {
    if (hiddenProp === undefined) setOwnHidden(next);
    onHiddenColumnsChange?.(next);
  };
  const [ownOrder, setOwnOrder] = useState<readonly string[] | undefined>(defaultColumnOrder);
  const order = columnOrder ?? ownOrder;
  const setOrder = (next: string[]) => {
    if (columnOrder === undefined) setOwnOrder(next);
    onColumnOrderChange?.(next);
  };
  const selectable = !!selected && !!onSelectedChange;
  const expandable = !!renderExpanded;
  const tableId = useId();

  // open rows: as told (controlled) or our own
  const [ownOpen, setOwnOpen] = useState<ReadonlySet<string>>(() => new Set(defaultExpanded ?? []));
  const open = expanded ?? ownOpen;
  const setOpen = (next: Set<string>) => {
    if (expanded === undefined) setOwnOpen(next);
    onExpandedChange?.(next);
  };
  const toggleOpen = (key: string) => {
    if (open.has(key)) {
      const next = new Set(open);
      next.delete(key);
      setOpen(next);
    } else setOpen(singleExpand ? new Set([key]) : new Set([...open, key]));
  };
  // A row that closes keeps its detail while the detail folds away.
  const [wasOpen, setWasOpen] = useState(open);
  const [closing, setClosing] = useState<ReadonlySet<string>>(new Set());
  if (wasOpen !== open) {
    setWasOpen(open);
    const gone = [...wasOpen].filter((k) => !open.has(k));
    const still = [...closing].filter((k) => !open.has(k));
    if (gone.length > 0 || still.length !== closing.size) setClosing(new Set([...still, ...gone]));
  }
  useEffect(() => {
    if (closing.size === 0) return;
    const t = setTimeout(() => setClosing(new Set()), EXIT_MS);
    return () => clearTimeout(t);
  }, [closing]);
  // the rows whose children show, the folded groups, the resized columns: as told or our own
  const [ownTree, setOwnTree] = useState<ReadonlySet<string>>(() => new Set(defaultExpandedTree ?? []));
  const treeOpen = expandedTree ?? ownTree;
  const toggleTree = (key: string) => {
    const next = new Set(treeOpen);
    if (!next.delete(key)) next.add(key);
    if (expandedTree === undefined) setOwnTree(next);
    onExpandedTreeChange?.(next);
  };
  const [ownFolded, setOwnFolded] = useState<ReadonlySet<string>>(
    () => new Set(defaultCollapsedGroups ?? []),
  );
  const folded = collapsedGroups ?? ownFolded;
  const toggleGroup = (group: string) => {
    const next = new Set(folded);
    if (!next.delete(group)) next.add(group);
    if (collapsedGroups === undefined) setOwnFolded(next);
    onCollapsedGroupsChange?.(next);
  };
  const [ownWidths, setOwnWidths] = useState<ColumnWidths>(defaultColumnWidths ?? {});
  const widths = columnWidths ?? ownWidths;
  const setWidths = (next: Record<string, number>) => {
    if (columnWidths === undefined) setOwnWidths(next);
    onColumnWidthsChange?.(next);
  };
  const [resizing, setResizing] = useState<string | null>(null);
  const drag = useRef<{
    id: string;
    x: number;
    width: number;
    min: number;
    max: number;
    sign: number;
  } | null>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const tableRef = useRef<HTMLTableElement>(null);

  const arranged = useMemo(() => arrangeColumns(columns, order), [columns, order]);
  const shown = useMemo(() => arranged.filter((c) => !hidden.has(c.id)), [arranged, hidden]);
  const hiddenList = arranged.filter((c) => hidden.has(c.id));
  const nameOf = (c: Column<T>) => c.title ?? (typeof c.header === 'string' ? c.header : c.id);
  const canSort = (c: Column<T>) =>
    c.sortable === false ? false : !!c.sortValue || (manualSort && c.sortable === true);

  /** Orders rows that stand side by side (the table's, a group's, a parent's children); null without an order. */
  const sorter = useMemo(() => {
    const col = sort ? columns.find((c) => c.id === sort.column) : undefined;
    if (!sort || manualSort || !col?.sortValue || col.sortable === false) return null;
    const by = col.sortValue;
    const dir = sort.direction === 'asc' ? 1 : -1;
    return (list: readonly T[]): readonly T[] => [...list].sort((a, b) => dir * compare(by(a), by(b)));
  }, [columns, sort, manualSort]);
  const ordered = useMemo(() => (sorter ? sorter(rows) : rows), [rows, sorter]);

  const tree = !!getSubRows;
  const grouped = !!groupBy;
  // What shows, top to bottom: the groups in their order, each with its rows
  // in theirs, and under an open row its children.
  const bands = useMemo(() => {
    let sections: { group: string | undefined; rows: readonly T[] }[];
    if (!groupBy) sections = [{ group: undefined, rows: ordered }];
    else {
      const byGroup = new Map<string, T[]>();
      for (const row of rows) {
        const group = groupBy(row);
        if (!byGroup.has(group)) byGroup.set(group, []);
      }
      for (const row of ordered) byGroup.get(groupBy(row))?.push(row);
      const names = [...byGroup.keys()];
      if (typeof groupOrder === 'function') names.sort(groupOrder);
      else if (groupOrder) {
        const rank = (group: string) => {
          const at = groupOrder.indexOf(group);
          return at < 0 ? groupOrder.length : at;
        };
        names.sort((a, b) => rank(a) - rank(b));
      }
      sections = names.map((group) => ({ group, rows: byGroup.get(group) ?? [] }));
    }
    let start = 0;
    return sections.map(({ group, rows: list }): Band<T> => {
      const band: Band<T> = { group, rows: list, keys: [], entries: [], start };
      const walk = (siblings: readonly T[], level: number, parent: string | undefined, visible: boolean) => {
        for (const row of siblings) {
          const key = rowKey(row);
          band.keys.push(key);
          const children = getSubRows?.(row);
          const branch = !!children && children.length > 0;
          const isOpen = branch && treeOpen.has(key);
          if (visible) band.entries.push({ row, key, level, parent, branch, open: isOpen });
          if (children && branch)
            walk(sorter ? sorter(children) : children, level + 1, key, visible && isOpen);
        }
      };
      walk(list, 1, undefined, group === undefined || !collapsibleGroups || !folded.has(group));
      start += band.entries.length;
      return band;
    });
  }, [rows, ordered, sorter, rowKey, groupBy, groupOrder, collapsibleGroups, folded, getSubRows, treeOpen]);

  const keys = useMemo(() => bands.flatMap((band) => band.keys), [bands]);
  const selectedCount = selectable ? keys.filter((k) => selected.has(k)).length : 0;

  const toggleSort = (id: string) => {
    if (!sort || sort.column !== id) setSort({ column: id, direction: 'asc' });
    else setSort(sort.direction === 'asc' ? { column: id, direction: 'desc' } : undefined);
  };

  // The columns as they are laid out: pinned ones at their edge.
  const laid = useMemo(
    () =>
      shown.some((c) => c.pin)
        ? [
            ...shown.filter((c) => c.pin === 'start'),
            ...shown.filter((c) => !c.pin),
            ...shown.filter((c) => c.pin === 'end'),
          ]
        : shown,
    [shown],
  );
  const leads = (selectable ? 1 : 0) + (expandable ? 1 : 0);
  const hasActions = !!rowActions;
  const phone = useSyncExternalStore(onPhoneChange, onPhone, offPhone);
  const actionsPinned = hasActions && (pinRowActions === 'always' || (pinRowActions === 'wide' && !phone));
  const sizable = (c: Column<T>) => c.resizable ?? resizableColumns;
  // Once every column has a width of its own, an empty one takes what they leave.
  const filler = laid.length > 0 && laid.every((c) => widths[c.id] !== undefined);
  const span = laid.length + leads + (filler ? 1 : 0) + (hasActions ? 1 : 0);

  // Pinned cells, counted from their edge: the checkboxes and chevrons stay
  // with columns pinned at the start, the actions are always at the end.
  const startColumns = laid.filter((c) => c.pin === 'start');
  const endColumns = laid.filter((c) => c.pin === 'end');
  const startPins = startColumns.length > 0 ? leads + startColumns.length : 0;
  const endPins = endColumns.length + (actionsPinned ? 1 : 0);
  const pinAt = (side: Pin['side'], n: number): Pin => ({
    side,
    edge: n === (side === 'start' ? startPins : endPins) - 1 || undefined,
    offset: `var(--_pin-${side === 'start' ? 's' : 'e'}${n})`,
  });
  const leadPin = (n: number) => (startPins > 0 ? pinAt('start', n) : undefined);
  const columnPin = (c: Column<T>) =>
    c.pin === 'start'
      ? pinAt('start', leads + startColumns.indexOf(c))
      : c.pin === 'end'
        ? pinAt('end', endPins - 1 - endColumns.indexOf(c))
        : undefined;
  const actionsPin = actionsPinned ? pinAt('end', 0) : undefined;
  /** A cell's own style: where it sticks, a resized width. Nothing when it has neither. */
  const styleOf = (pin: Pin | undefined, width?: number, given?: string): CSSProperties | undefined => {
    if (!pin && width === undefined && !given) return undefined;
    return {
      ...(given ? { width: given } : null),
      ...(width !== undefined ? { width, minWidth: width, maxWidth: width } : null),
      ...(pin ? { '--_pin': pin.offset } : null),
    } as CSSProperties;
  };

  // Where pinned columns stick and what is scrolled out of view are read from
  // the layout: after every render, and whenever a size changes.
  const pinned = startPins > 0 || endPins > 0;
  const measured = pinned || laid.some(sizable);
  useLayoutEffect(() => {
    const wrap = wrapRef.current;
    const table = tableRef.current;
    if (!measured || !wrap || !table) return;
    placeColumns(table);
    markScrolled(wrap, table);
  });
  const layoutKey = measured
    ? [leads, filler, hasActions, actionsPinned, ...laid.map((c) => c.id)].join('/')
    : '';
  useEffect(() => {
    const wrap = wrapRef.current;
    const table = tableRef.current;
    if (!measured || !wrap || !table || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => {
      placeColumns(table);
      markScrolled(wrap, table);
    });
    observer.observe(wrap);
    observer.observe(table);
    for (const cell of Array.from(table.tHead?.rows[0]?.cells ?? [])) observer.observe(cell);
    return () => observer.disconnect();
  }, [measured, layoutKey]);

  // Resizing: the handle follows the pointer it captured; the keyboard moves it in steps.
  const limits = (c: Column<T>) => ({ min: c.minWidth ?? MIN_WIDTH, max: c.maxWidth ?? Infinity });
  const setWidth = (id: string, width: number) => {
    const next = Math.round(width);
    if (widths[id] !== next) setWidths({ ...widths, [id]: next });
  };
  const resetWidth = (id: string) => {
    if (widths[id] === undefined) return;
    setWidths(Object.fromEntries(Object.entries(widths).filter(([key]) => key !== id)));
  };
  const widthNow = (handle: HTMLElement) => handle.closest('th')?.getBoundingClientRect().width ?? 0;
  const startResize = (c: Column<T>, e: PointerEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    e.preventDefault(); // no text is selected along the way
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = {
      id: c.id,
      x: e.clientX,
      width: widthNow(e.currentTarget),
      sign: c.pin === 'end' ? -1 : 1,
      ...limits(c),
    };
    setResizing(c.id);
  };
  const moveResize = (e: PointerEvent<HTMLElement>) => {
    const d = drag.current;
    if (d) setWidth(d.id, clamp(d.width + d.sign * (e.clientX - d.x), d.min, d.max));
  };
  const endResize = () => {
    drag.current = null;
    setResizing(null);
  };
  const keyResize = (c: Column<T>, e: KeyboardEvent<HTMLElement>) => {
    const { min, max } = limits(c);
    const now = widths[c.id] ?? widthNow(e.currentTarget);
    // the arrows move the edge; a column pinned at the end has it at its start
    const step = (e.shiftKey ? 40 : 8) * (c.pin === 'end' ? -1 : 1);
    let next: number;
    if (e.key === 'ArrowRight') next = now + step;
    else if (e.key === 'ArrowLeft') next = now - step;
    else if (e.key === 'Home') next = min;
    else if (e.key === 'End' && Number.isFinite(max)) next = max;
    else if (e.key === 'Enter') {
      e.preventDefault();
      resetWidth(c.id);
      return;
    } else return;
    e.preventDefault();
    setWidth(c.id, clamp(next, min, max));
  };

  // Moving columns: a header carried by the pointer, or the column menu's
  // items. A column moves among the shown ones pinned as it is, up to the
  // nearest either side that cannot move.
  const movable = (c: Column<T>) => c.reorderable ?? reorderableColumns;
  const runOf = (c: Column<T>): Column<T>[] => {
    const group = laid.filter((x) => x.pin === c.pin);
    const at = group.indexOf(c);
    if (at < 0 || !movable(c)) return [c];
    let start = at;
    let end = at;
    for (let prev = group[start - 1]; prev && movable(prev); prev = group[start - 1]) start--;
    for (let next = group[end + 1]; next && movable(next); next = group[end + 1]) end++;
    return group.slice(start, end + 1);
  };
  /** Puts a column at a place among the others of its run (`to` counts them without it). */
  const moveColumn = (id: string, run: readonly string[], to: number) => {
    const from = run.indexOf(id);
    if (from < 0 || to === from) return;
    const others = run.filter((x) => x !== id);
    const full = arranged.map((c) => c.id).filter((x) => x !== id);
    const next = others[to];
    const prev = others[to - 1];
    const at = next !== undefined ? full.indexOf(next) : prev !== undefined ? full.indexOf(prev) + 1 : -1;
    if (at < 0) return;
    full.splice(at, 0, id);
    setOrder(full);
  };
  const [carried, setCarried] = useState<string | null>(null);
  const carry = useRef<Carry | null>(null);
  const lineRef = useRef<HTMLDivElement>(null);
  // a drop lands with the columns as they are by then
  const dropRef = useRef(moveColumn);
  useLayoutEffect(() => {
    dropRef.current = moveColumn;
  });
  useEffect(() => () => carry.current?.stop(), []);

  /** Draws the carry: the header where it is held, the line where it would land. */
  const paintCarry = (p: Carry) => {
    const wrap = wrapRef.current;
    const table = tableRef.current;
    const self = p.run[p.from];
    const first = p.run[0];
    const last = p.run[p.run.length - 1];
    if (!wrap || !table || !self || !first || !last) return;
    const left = clamp(contentX(wrap, p.clientX) - p.grab, first.left, last.left + last.width - self.width);
    p.th.style.setProperty('--_dx', `${left - self.left}px`);
    // it has passed a column once its middle reaches that one's (and at the very end, it has)
    const middle = left + self.width / 2;
    p.to = p.run.filter((h, i) => {
      const theirs = h.left + h.width / 2;
      return i < p.from ? theirs < middle : i > p.from && theirs <= middle;
    }).length;
    const line = lineRef.current;
    if (!line) return;
    const gap = p.run[p.to];
    if (p.to === p.from || !gap) {
      delete line.dataset.on;
      return;
    }
    line.style.left = `${p.to < p.from ? gap.left : gap.left + gap.width}px`;
    line.style.top = `${table.offsetTop}px`;
    line.style.height = `${table.offsetHeight}px`;
    line.dataset.on = 'true';
  };
  const endCarry = (commit: boolean) => {
    const p = carry.current;
    if (!p) return;
    carry.current = null;
    p.stop();
    p.th.style.removeProperty('--_dx');
    if (lineRef.current) delete lineRef.current.dataset.on;
    if (!p.lifted) return;
    if (p.th.hasPointerCapture?.(p.pointerId)) p.th.releasePointerCapture(p.pointerId);
    swallowClick();
    setCarried(null);
    if (commit && p.to !== p.from)
      dropRef.current(
        p.id,
        p.run.map((h) => h.id),
        p.to,
      );
  };
  const liftCarry = (p: Carry) => {
    const wrap = wrapRef.current;
    const cells = Array.from(tableRef.current?.tHead?.rows[0]?.cells ?? []);
    if (!wrap) return;
    const base = wrap.getBoundingClientRect().left + wrap.clientLeft - wrap.scrollLeft;
    p.run = p.run.map((h) => {
      const box = cells.find((cell) => cell.dataset.column === h.id)?.getBoundingClientRect();
      return { id: h.id, left: (box?.left ?? 0) - base, width: box?.width ?? 0 };
    });
    const self = p.run[p.from];
    p.grab = contentX(wrap, p.x) - (self?.left ?? 0);
    p.lifted = true;
    try {
      p.th.setPointerCapture(p.pointerId);
    } catch {
      // a pointer that is already gone: the carry ends when it is let go
    }
    window.getSelection?.()?.removeAllRanges();
    setCarried(p.id);
    // near either side of a table wider than its place, the table scrolls
    const tick = () => {
      if (carry.current !== p) return;
      const box = wrap.getBoundingClientRect();
      const by =
        p.clientX < box.left + CARRY_EDGE
          ? -CARRY_SPEED * Math.min(1, (box.left + CARRY_EDGE - p.clientX) / CARRY_EDGE)
          : p.clientX > box.right - CARRY_EDGE
            ? CARRY_SPEED * Math.min(1, (p.clientX - (box.right - CARRY_EDGE)) / CARRY_EDGE)
            : 0;
      if (by !== 0 && wrap.scrollWidth > wrap.clientWidth) {
        const before = wrap.scrollLeft;
        wrap.scrollLeft = before + by;
        if (wrap.scrollLeft !== before) paintCarry(p);
      }
      p.frame = requestAnimationFrame(tick);
    };
    if (typeof requestAnimationFrame === 'function') p.frame = requestAnimationFrame(tick);
  };
  const pressHeader = (c: Column<T>, e: PointerEvent<HTMLElement>) => {
    if (carry.current || e.button !== 0 || e.pointerType === 'touch') return;
    // the resize handle and the hidden columns' button keep their own presses
    if (e.target instanceof Element && e.target.closest(`[role="separator"], .${styles.hiddenButton}`))
      return;
    const run = runOf(c);
    if (run.length < 2) return;
    const p: Carry = {
      id: c.id,
      pointerId: e.pointerId,
      x: e.clientX,
      th: e.currentTarget,
      lifted: false,
      run: run.map((x) => ({ id: x.id, left: 0, width: 0 })),
      from: run.indexOf(c),
      to: run.indexOf(c),
      grab: 0,
      clientX: e.clientX,
      frame: 0,
      stop: () => undefined,
    };
    const onMove = (ev: globalThis.PointerEvent) => {
      if (ev.pointerId !== p.pointerId) return;
      p.clientX = ev.clientX;
      if (!p.lifted) {
        if (Math.abs(ev.clientX - p.x) < CARRY_THRESHOLD) return;
        liftCarry(p);
      }
      paintCarry(p);
    };
    const onUp = (ev: globalThis.PointerEvent) => {
      if (ev.pointerId === p.pointerId) endCarry(true);
    };
    const onCancel = (ev: globalThis.PointerEvent) => {
      if (ev.pointerId === p.pointerId) endCarry(false);
    };
    const onKey = (ev: globalThis.KeyboardEvent) => {
      if (ev.key !== 'Escape' || !p.lifted) return;
      ev.preventDefault();
      ev.stopPropagation();
      endCarry(false);
    };
    document.addEventListener('pointermove', onMove);
    document.addEventListener('pointerup', onUp);
    document.addEventListener('pointercancel', onCancel);
    document.addEventListener('keydown', onKey, true);
    p.stop = () => {
      if (typeof cancelAnimationFrame === 'function') cancelAnimationFrame(p.frame);
      document.removeEventListener('pointermove', onMove);
      document.removeEventListener('pointerup', onUp);
      document.removeEventListener('pointercancel', onCancel);
      document.removeEventListener('keydown', onKey, true);
    };
    carry.current = p;
  };

  // With headers that move, a column menu opens on a click, not on the press
  // (a press may become a carry): its trigger is told whether it is open.
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const menuWasOpen = useRef(false);

  const header = (c: Column<T>, index: number) => {
    const name =
      c.unit === undefined || c.unit === null ? (
        c.header
      ) : (
        <span>
          {c.header}
          <span className={styles.unit}>{c.unit}</span>
        </span>
      );
    const active = sort?.column === c.id;
    const icon = active ? sort.direction === 'asc' ? <ArrowUp /> : <ArrowDown /> : null;
    if (columnMenu) {
      const hideable = c.hideable ?? index > 0;
      const sortable = canSort(c);
      const run = runOf(c);
      const moves = run.length > 1;
      const at = run.indexOf(c);
      const ids = run.map((x) => x.id);
      return (
        <Menu
          align="start"
          {...(moves
            ? {
                open: menuFor === c.id,
                onOpenChange: (open: boolean) => setMenuFor(open ? c.id : null),
              }
            : null)}
          trigger={
            <button
              type="button"
              className={styles.sort}
              data-active={active}
              data-menu="true"
              {...(moves
                ? {
                    onPointerDown: (e: PointerEvent<HTMLButtonElement>) => {
                      if (e.button !== 0 || e.ctrlKey) return;
                      // the menu opens on the click that follows, unless the press carried the header
                      menuWasOpen.current = menuFor === c.id;
                      e.preventDefault();
                    },
                    onClick: () => {
                      if (!menuWasOpen.current) setMenuFor(c.id);
                      menuWasOpen.current = false;
                    },
                  }
                : null)}
            >
              {name}
              {icon ?? <ChevronDown />}
            </button>
          }
        >
          {sortable ? (
            <>
              <MenuItem icon={<ArrowUp />} onSelect={() => setSort({ column: c.id, direction: 'asc' })}>
                {columnMenu.sortAscending}
              </MenuItem>
              <MenuItem icon={<ArrowDown />} onSelect={() => setSort({ column: c.id, direction: 'desc' })}>
                {columnMenu.sortDescending}
              </MenuItem>
              {active ? (
                <MenuItem icon={<X />} onSelect={() => setSort(undefined)}>
                  {columnMenu.clearSort}
                </MenuItem>
              ) : null}
            </>
          ) : null}
          {sortable && moves ? <MenuSeparator /> : null}
          {moves ? (
            <>
              <MenuItem
                icon={<ArrowLeft />}
                disabled={at === 0}
                onSelect={() => moveColumn(c.id, ids, at - 1)}
              >
                {columnMenu.moveLeft ?? 'Move left'}
              </MenuItem>
              <MenuItem
                icon={<ArrowRight />}
                disabled={at === run.length - 1}
                onSelect={() => moveColumn(c.id, ids, at + 1)}
              >
                {columnMenu.moveRight ?? 'Move right'}
              </MenuItem>
            </>
          ) : null}
          {(sortable || moves) && hideable ? <MenuSeparator /> : null}
          {hideable ? (
            <MenuItem icon={<EyeOff />} onSelect={() => setHidden(new Set([...hidden, c.id]))}>
              {columnMenu.hideColumn}
            </MenuItem>
          ) : null}
        </Menu>
      );
    }
    if (!canSort(c)) return name;
    return (
      <button type="button" className={styles.sort} data-active={active} onClick={() => toggleSort(c.id)}>
        {name}
        {icon ?? <ChevronsUpDown />}
      </button>
    );
  };

  const busy = loading || refreshing;
  const failed = error !== undefined && error !== null && error !== false && error !== '';
  const showRows = !loading && !failed;
  // where a detail's content starts: under the first column of data
  const indent = selectable && expandable ? 90 : selectable ? 56 : expandable ? 50 : 16;
  // a virtual table always scrolls within itself
  const boxHeight = maxHeight ?? (virtual ? VIRTUAL_HEIGHT : undefined);
  const wrapStyle =
    boxHeight !== undefined
      ? ({ '--table-max': typeof boxHeight === 'number' ? `${boxHeight}px` : boxHeight } as CSSProperties)
      : undefined;
  // a row's mark goes in whichever cell starts the row
  const markIn = selectable ? 'check' : expandable ? 'expand' : 'cell';

  // Virtual rows. What shows is a list of items (a group's header, a row with
  // its detail), each as tall as it was measured once drawn, or as guessed.
  // Only a window of them is drawn, between two empty rows as tall as those
  // left out above and below.
  const virtualOn = virtual && showRows && ordered.length > 0;
  const items = useMemo(() => {
    const out: Item<T>[] = [];
    if (!virtual) return out;
    bands.forEach((band, at) => {
      if (band.group !== undefined) out.push({ kind: 'group', id: `\u0000${band.group}`, band, at });
      band.entries.forEach((entry, j) =>
        out.push({
          kind: 'row',
          id: entry.key,
          entry,
          index: band.start + j,
          stripe: striped && j % 2 === 1,
          last: band.group !== undefined && j === band.entries.length - 1,
        }),
      );
    });
    return out;
  }, [virtual, bands, striped]);
  const itemAt = useMemo(() => new Map(items.map((item, i) => [item.id, i])), [items]);
  const [sizes, setSizes] = useState<ReadonlyMap<string, number>>(() => new Map());
  /** Every height measured so far, by item; `sizes` is a copy of it for drawing. */
  const seen = useRef(new Map<string, number>());
  const rowGuess = rowHeight !== undefined && rowHeight > 0 ? rowHeight : density === 'compact' ? 40 : 52;
  const groupGuess = density === 'compact' ? 32 : 38;
  // where each item starts, and how many rows of the table come before it
  const place = useMemo(() => {
    const n = items.length;
    const offsets = new Float64Array(n + 1);
    const before = new Uint32Array(n + 1);
    for (let i = 0; i < n; i++) {
      const item = items[i];
      const detail =
        item?.kind === 'row' &&
        expandable &&
        (rowExpandable?.(item.entry.row) ?? true) &&
        (open.has(item.id) || closing.has(item.id));
      const guess = item?.kind === 'group' ? groupGuess : rowGuess + (detail ? DETAIL_GUESS : 0);
      offsets[i + 1] = (offsets[i] ?? 0) + ((item && sizes.get(item.id)) ?? guess);
      before[i + 1] = (before[i] ?? 0) + (detail ? 2 : 1);
    }
    return { offsets, before };
  }, [items, sizes, rowGuess, groupGuess, expandable, rowExpandable, open, closing]);
  const offsetOf = (i: number) => place.offsets[i] ?? 0;
  const sizeAt = (i: number) => offsetOf(i + 1) - offsetOf(i);
  /** The item over a height from the top of the rows: the last one that starts at or above it. */
  const itemOver = (y: number) => {
    let low = 0;
    let high = Math.max(0, items.length - 1);
    while (low < high) {
      const mid = (low + high + 1) >> 1;
      if (offsetOf(mid) <= y) low = mid;
      else high = mid - 1;
    }
    return low;
  };
  const viewGuess = typeof maxHeight === 'number' ? maxHeight : VIRTUAL_HEIGHT;
  const beyond = Math.max(1, Math.round(overscan));
  const [win, setWin] = useState(() => ({ start: 0, end: Math.ceil(viewGuess / rowGuess) + beyond }));
  /** The row holding the focus: drawn wherever the window is. */
  const [held, setHeld] = useState<string | null>(null);
  /** The columns' widths as first laid out, kept while the rows change under them. */
  const [frozen, setFrozen] = useState<{ key: string; cells: readonly number[] } | null>(null);
  // laid out again when the columns change, or their headers' words (another language)
  const freezeKey = virtualOn
    ? [
        density,
        leads,
        filler,
        actionsPinned,
        ...laid.map((c) => `${c.id}:${widths[c.id] ?? ''}:${typeof c.header === 'string' ? c.header : ''}`),
      ].join('/')
    : '';
  const fixed = virtualOn && frozen?.key === freezeKey ? frozen.cells : null;
  /** A header cell's style, with its width as kept (virtual rows). */
  const fixedWidth = (style: CSSProperties | undefined, n: number): CSSProperties | undefined => {
    const width = fixed?.[n];
    return width === undefined ? style : { ...style, width };
  };
  const rowCount = 1 + (place.before[items.length] ?? 0);

  /** Moves the window when the view nears either of its edges. */
  const syncWindow = () => {
    const wrap = wrapRef.current;
    if (!virtualOn || !wrap) return;
    const n = items.length;
    const head = tableRef.current?.tHead?.offsetHeight ?? 0;
    const from = Math.max(0, wrap.scrollTop - head);
    const to = wrap.scrollTop + (wrap.clientHeight || viewGuess) - head;
    const first = itemOver(from);
    const last = Math.min(n, itemOver(Math.max(from, to - 1)) + 1);
    // drawn again once fewer than half the rows beyond either edge are left
    const margin = Math.max(1, Math.floor(beyond / 2));
    setWin((was) =>
      was.end <= n && was.start <= Math.max(0, first - margin) && was.end >= Math.min(n, last + margin)
        ? was
        : { start: Math.max(0, first - beyond), end: Math.min(n, last + beyond) },
    );
  };
  /**
   * Measures the rows drawn. Where one drawn above the view turns out taller
   * or shorter than it was taken to be, the table scrolls by as much, so
   * that what is in view stays where it is.
   */
  const measureRows = () => {
    const wrap = wrapRef.current;
    const table = tableRef.current;
    if (!virtualOn || !wrap || !table) return;
    const heights = new Map<number, number>();
    for (const tr of Array.from(table.querySelectorAll<HTMLElement>(':scope > tbody > tr[data-vi]'))) {
      const vi = Number(tr.dataset.vi);
      heights.set(vi, (heights.get(vi) ?? 0) + tr.getBoundingClientRect().height);
    }
    const head = table.tHead?.offsetHeight ?? 0;
    const first = itemOver(Math.max(0, wrap.scrollTop - head));
    const off = [...heights].filter(([vi, height]) => height > 0 && Math.abs(height - sizeAt(vi)) >= 0.5);
    if (off.length === 0) return;
    const shift = off.reduce((sum, [vi, height]) => (vi < first ? sum + height - sizeAt(vi) : sum), 0);
    if (shift !== 0) wrap.scrollTop += shift;
    for (const [vi, height] of off) {
      const item = items[vi];
      if (item) seen.current.set(item.id, height);
    }
    setSizes(new Map(seen.current));
  };
  /** Keeps the columns' widths as they are laid out now. */
  const freezeColumns = () => {
    const table = tableRef.current;
    if (!virtualOn || fixed || !table) return;
    const cells = Array.from(table.tHead?.rows[0]?.cells ?? []).map(
      (cell) => cell.getBoundingClientRect().width,
    );
    if (cells.length > 0 && cells.every((width) => width > 0)) setFrozen({ key: freezeKey, cells });
  };
  // After every draw (before it is seen): the columns kept, the rows measured,
  // the window moved if the rows or the view changed.
  const latest = useRef({ measureRows, syncWindow });
  const rowWatch = useRef<ResizeObserver | null>(null);
  const watched = useRef(new Set<Element>());
  useLayoutEffect(() => {
    latest.current = { measureRows, syncWindow };
    if (!virtualOn) return;
    freezeColumns();
    measureRows();
    syncWindow();
    // drawn rows that change height later (a detail folding open) are measured again
    const table = tableRef.current;
    if (!rowWatch.current && typeof ResizeObserver !== 'undefined')
      rowWatch.current = new ResizeObserver(() => latest.current.measureRows());
    const watch = rowWatch.current;
    if (!watch || !table) return;
    // the rows drawn now are watched, those no longer drawn are let go
    const now = new Set<Element>(table.querySelectorAll(':scope > tbody > tr[data-vi]'));
    for (const tr of watched.current) if (!now.has(tr)) watch.unobserve(tr);
    for (const tr of now) if (!watched.current.has(tr)) watch.observe(tr);
    watched.current = now;
  });
  useEffect(() => () => rowWatch.current?.disconnect(), []);
  // The box: a new width lays the columns out again, a new height moves the window.
  useEffect(() => {
    const wrap = wrapRef.current;
    if (!virtualOn || !wrap || typeof ResizeObserver === 'undefined') return;
    let width = wrap.clientWidth;
    let height = wrap.clientHeight;
    const observer = new ResizeObserver(() => {
      if (Math.abs(wrap.clientWidth - width) >= 1) setFrozen(null);
      if (wrap.clientHeight !== height) latest.current.syncWindow();
      width = wrap.clientWidth;
      height = wrap.clientHeight;
    });
    observer.observe(wrap);
    return () => observer.disconnect();
  }, [virtualOn]);

  const onVirtualFocus = (e: FocusEvent<HTMLDivElement>) => {
    const tr = e.target instanceof Element ? e.target.closest<HTMLElement>('tr[data-vi]') : null;
    const item = tr && e.currentTarget.contains(tr) ? items[Number(tr.dataset.vi)] : undefined;
    setHeld(item ? item.id : null);
  };
  const onVirtualBlur = (e: FocusEvent<HTMLDivElement>) => {
    if (!(e.relatedTarget instanceof Node) || !e.currentTarget.contains(e.relatedTarget)) setHeld(null);
  };
  /** Page Up, Page Down, Home and End scroll the rows, from the table or from anything in it but a field. */
  const onVirtualKeys = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const target = e.target instanceof Element ? e.target : null;
    if (!target || !e.currentTarget.contains(target)) return; // a menu opened from a row is its own
    if (target.closest(FIELDS)) return;
    const wrap = e.currentTarget;
    const head = tableRef.current?.tHead?.offsetHeight ?? 0;
    const page = Math.max(rowGuess, ((wrap.clientHeight || viewGuess) - head) * 0.875);
    let to: number;
    if (e.key === 'PageDown') to = wrap.scrollTop + page;
    else if (e.key === 'PageUp') to = wrap.scrollTop - page;
    else if (e.key === 'Home') to = 0;
    else if (e.key === 'End') to = wrap.scrollHeight || head + offsetOf(items.length);
    else return;
    e.preventDefault();
    wrap.scrollTop = Math.max(0, to);
    syncWindow();
  };

  /** Arrow left on a shut (or childless) branch goes to its parent's chevron. */
  const focusBranch = (from: HTMLElement, key: string | undefined) => {
    if (key === undefined) return;
    for (const tr of Array.from(from.closest('tbody')?.rows ?? [])) {
      if (tr.dataset.key === key) tr.querySelector<HTMLElement>('[data-part="tree-toggle"]')?.focus();
    }
  };

  const groupRow = (band: Band<T>, group: string, at: number, slot?: Slot) => {
    const shut = collapsibleGroups && folded.has(group);
    const titleId = `${tableId}-group-${at}`;
    const picked = selectable ? band.keys.filter((k) => selected.has(k)).length : 0;
    return (
      <tr
        className={styles.groupRow}
        data-collapsed={shut || undefined}
        data-vi={slot?.vi}
        aria-rowindex={slot?.row}
      >
        <th
          // one body holds every group of a virtual table: the title heads its own row
          scope={slot ? 'row' : 'rowgroup'}
          colSpan={span}
          className={styles.groupCell}
          data-collapsible={collapsibleGroups || undefined}
          onClick={
            collapsibleGroups
              ? (e: MouseEvent<HTMLElement>) => {
                  if (!(e.target instanceof Element && e.target.closest(CONTROLS))) toggleGroup(group);
                }
              : undefined
          }
        >
          <div className={styles.groupInner}>
            {selectable ? (
              <span className={styles.groupCheck}>
                <Checkbox
                  aria-label={groupSelectLabel?.(group) ?? group}
                  checked={band.keys.length > 0 && picked === band.keys.length}
                  indeterminate={picked > 0 && picked < band.keys.length}
                  onChange={(e) => {
                    const next = new Set(selected);
                    for (const k of band.keys) {
                      if (e.target.checked) next.add(k);
                      else next.delete(k);
                    }
                    onSelectedChange(next);
                  }}
                />
              </span>
            ) : null}
            {collapsibleGroups ? (
              <button
                type="button"
                className={cx(styles.expander, styles.groupToggle)}
                aria-expanded={!shut}
                aria-labelledby={titleId}
                data-open={!shut || undefined}
                onClick={() => toggleGroup(group)}
              >
                <ChevronRight />
              </button>
            ) : null}
            <span id={titleId} className={styles.groupTitle}>
              {groupHeader ? groupHeader(group, band.rows) : group}
            </span>
            <span className={styles.groupCount}>{band.rows.length}</span>
          </div>
        </th>
      </tr>
    );
  };

  const renderRow = (entry: Entry<T>, i: number, stripe: boolean, slot?: Slot) => {
    const { row, key } = entry;
    const isSelected = selectable && selected.has(key);
    const canOpen = expandable && (rowExpandable?.(row) ?? true);
    const isOpen = canOpen && open.has(key);
    const detail = canOpen && (isOpen || closing.has(key));
    const detailId = `${tableId}-detail-${i}`;
    const tone = rowMark?.(row);
    const said = tone ? rowMarkLabel?.(row) : undefined;
    const mark = tone ? (
      <>
        <span className={styles.mark} data-tone={tone} aria-hidden />
        {said ? <VisuallyHidden>{said}</VisuallyHidden> : null}
      </>
    ) : null;
    const checkPin = leadPin(0);
    const expandPin = leadPin(selectable ? 1 : 0);
    return (
      <Fragment key={key}>
        <tr
          data-key={key}
          data-selected={isSelected || undefined}
          data-clickable={onRowClick ? true : undefined}
          data-tone={rowTone?.(row)}
          data-expanded={isOpen || undefined}
          data-stripe={stripe || undefined}
          data-mark={tone}
          aria-level={tree ? entry.level : undefined}
          aria-expanded={entry.branch ? entry.open : undefined}
          data-vi={slot?.vi}
          data-group-end={(slot?.last && !detail) || undefined}
          aria-rowindex={slot?.row}
          className={styles.tr}
          onClick={onRowClick ? () => onRowClick(row) : undefined}
        >
          {selectable ? (
            <td
              className={cx(styles.td, styles.check)}
              data-pin={checkPin?.side}
              data-pin-edge={checkPin?.edge}
              style={styleOf(checkPin)}
              onClick={(e) => e.stopPropagation()}
            >
              {markIn === 'check' ? mark : null}
              <Checkbox
                aria-label={selectLabel?.(row) ?? key}
                checked={isSelected}
                onChange={(e) => {
                  const next = new Set(selected);
                  if (e.target.checked) next.add(key);
                  else next.delete(key);
                  onSelectedChange(next);
                }}
              />
            </td>
          ) : null}
          {expandable ? (
            <td
              className={cx(styles.td, styles.expandCol)}
              data-pin={expandPin?.side}
              data-pin-edge={expandPin?.edge}
              style={styleOf(expandPin)}
              onClick={(e) => e.stopPropagation()}
            >
              {markIn === 'expand' ? mark : null}
              {canOpen ? (
                <button
                  type="button"
                  className={styles.expander}
                  aria-expanded={isOpen}
                  aria-controls={detail ? detailId : undefined}
                  aria-label={expandLabel?.(row) ?? key}
                  data-open={isOpen || undefined}
                  onClick={() => toggleOpen(key)}
                >
                  <ChevronRight />
                </button>
              ) : null}
            </td>
          ) : null}
          {laid.map((c, at) => {
            const width = widths[c.id];
            const pin = columnPin(c);
            let content = c.cell(row, i);
            if (tree && at === 0)
              content = (
                <div className={styles.treeCell} style={{ '--_depth': entry.level - 1 } as CSSProperties}>
                  {entry.branch ? (
                    <button
                      type="button"
                      className={cx(styles.expander, styles.treeToggle)}
                      data-part="tree-toggle"
                      aria-expanded={entry.open}
                      aria-label={subRowsLabel?.(row) ?? key}
                      data-open={entry.open || undefined}
                      onClick={(e) => {
                        e.stopPropagation(); // it opens the branch, not the row
                        toggleTree(key);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === 'ArrowRight' && !entry.open) toggleTree(key);
                        else if (e.key === 'ArrowLeft' && entry.open) toggleTree(key);
                        else if (e.key === 'ArrowLeft') focusBranch(e.currentTarget, entry.parent);
                        else return;
                        e.preventDefault();
                      }}
                    >
                      <ChevronRight />
                    </button>
                  ) : (
                    <span className={styles.treeLeaf} aria-hidden />
                  )}
                  <div className={styles.treeBody}>{content}</div>
                </div>
              );
            // a virtual table's cells keep to their column, kept as first laid out
            if (width !== undefined || virtualOn) content = <div className={styles.clip}>{content}</div>;
            return (
              <td
                key={c.id}
                data-align={c.align ?? (c.numeric ? 'end' : 'start')}
                data-num={c.numeric || undefined}
                data-nowrap={c.nowrap || undefined}
                data-truncate={c.truncate || undefined}
                data-pin={pin?.side}
                data-pin-edge={pin?.edge}
                data-sized={width !== undefined || undefined}
                data-carried={carried === c.id || undefined}
                title={c.cellTitle?.(row)}
                className={cx(styles.td, c.className)}
                style={styleOf(pin, width)}
              >
                {at === 0 && markIn === 'cell' ? mark : null}
                {content}
              </td>
            );
          })}
          {filler ? <td aria-hidden className={cx(styles.td, styles.filler)} /> : null}
          {rowActions ? (
            <td
              className={cx(styles.td, styles.actionsCol)}
              data-reveal={revealRowActions}
              data-pin={actionsPin?.side}
              data-pin-edge={actionsPin?.edge}
              style={styleOf(actionsPin)}
              onClick={(e) => e.stopPropagation()}
            >
              <div className={styles.actions}>{rowActions(row)}</div>
            </td>
          ) : null}
        </tr>
        {detail ? (
          <tr
            id={detailId}
            data-detail-for={key}
            data-state={isOpen ? 'open' : 'closed'}
            data-vi={slot?.vi}
            data-group-end={slot?.last || undefined}
            aria-rowindex={slot ? slot.row + 1 : undefined}
            className={styles.detailRow}
          >
            <td colSpan={span} className={styles.detailCell}>
              <div className={styles.detailFold}>
                <div className={styles.detailClip}>
                  <div className={styles.detail} style={{ '--table-indent': `${indent}px` } as CSSProperties}>
                    {renderExpanded?.(row)}
                  </div>
                </div>
              </div>
            </td>
          </tr>
        ) : null}
      </Fragment>
    );
  };

  const rowsOf = (band: Band<T>) =>
    band.entries.map((entry, j) => renderRow(entry, band.start + j, striped && j % 2 === 1));
  /** A virtual table's rows: the window, the row holding the focus, and empty rows as tall as what is left out. */
  const virtualRows = () => {
    const n = items.length;
    const end = Math.min(win.end, n);
    const start = Math.min(win.start, end);
    const drawn: number[] = [];
    for (let i = start; i < end; i++) drawn.push(i);
    const focused = held === null ? undefined : itemAt.get(held);
    if (focused !== undefined && focused < start) drawn.unshift(focused);
    else if (focused !== undefined && focused >= end) drawn.push(focused);
    const out: ReactNode[] = [];
    const gap = (from: number, to: number, key: string) => {
      if (to <= from) return;
      out.push(
        <tr key={key} className={styles.gap} aria-hidden>
          <td colSpan={span} style={{ height: offsetOf(to) - offsetOf(from) }} />
        </tr>,
      );
    };
    let next = 0;
    for (const i of drawn) {
      const item = items[i];
      if (!item) continue;
      gap(next, i, next === 0 ? 'gap-start' : `gap-${next}`);
      const slot = { vi: i, row: 2 + (place.before[i] ?? 0), last: item.kind === 'row' && item.last };
      out.push(
        item.kind === 'group' ? (
          <Fragment key={item.id}>{groupRow(item.band, item.band.group ?? '', item.at, slot)}</Fragment>
        ) : (
          renderRow(item.entry, item.index, item.stripe, slot)
        ),
      );
      next = i + 1;
    }
    gap(next, n, 'gap-end');
    return out;
  };
  const totals = summary && showRows && rows.length > 0 ? summary(rows) : undefined;
  const headCheckPin = leadPin(0);
  const headExpandPin = leadPin(selectable ? 1 : 0);
  const reorderable = laid.some(movable);

  return (
    <div
      ref={wrapRef}
      className={cx(styles.wrap, 'table-wrap', className)}
      data-scroll={boxHeight !== undefined || undefined}
      data-pin-start={startPins > 0 || undefined}
      data-pin-end={endPins > 0 || undefined}
      data-virtual={virtualOn || undefined}
      // a virtual table is scrolled with the keys too: it takes the focus
      tabIndex={virtualOn ? 0 : undefined}
      style={wrapStyle}
      onScroll={
        pinned || virtualOn
          ? (e) => {
              if (pinned && tableRef.current) markScrolled(e.currentTarget, tableRef.current);
              if (virtualOn && e.target === e.currentTarget) syncWindow();
            }
          : undefined
      }
      onFocus={virtualOn ? onVirtualFocus : undefined}
      onBlur={virtualOn ? onVirtualBlur : undefined}
      onKeyDown={virtualOn ? onVirtualKeys : undefined}
    >
      {reorderable ? <div ref={lineRef} className={styles.dropLine} aria-hidden /> : null}
      {refreshing && !loading ? (
        <div className={styles.refresh}>
          <span className={styles.refreshPill} role="status">
            <Spinner size={14} />
            {refreshingLabel}
          </span>
        </div>
      ) : null}
      <table
        ref={tableRef}
        className={styles.table}
        data-density={density}
        data-fit={shown.some((c) => c.truncate) || undefined}
        data-sticky={stickyHeader || virtualOn || undefined}
        data-virtual={virtualOn || undefined}
        data-refreshing={(refreshing && !loading) || undefined}
        data-lined={lined || undefined}
        data-striped={(striped && showRows && ordered.length > 0) || undefined}
        data-resizing={resizing !== null || undefined}
        data-carrying={carried !== null || undefined}
        aria-label={label}
        aria-busy={busy || undefined}
        aria-rowcount={virtualOn ? rowCount + (totals ? 1 : 0) : undefined}
        style={
          virtualOn
            ? ({
                ...(rowHeight !== undefined ? { '--_row': `${rowHeight}px` } : null),
                ...(fixed ? { tableLayout: 'fixed', width: fixed.reduce((a, b) => a + b, 0) } : null),
              } as CSSProperties)
            : undefined
        }
      >
        <thead>
          <tr aria-rowindex={virtualOn ? 1 : undefined}>
            {selectable ? (
              <th
                scope="col"
                className={cx(styles.th, styles.check)}
                data-pin={headCheckPin?.side}
                data-pin-edge={headCheckPin?.edge}
                style={fixedWidth(styleOf(headCheckPin), 0)}
              >
                <Checkbox
                  aria-label={selectAllLabel}
                  checked={keys.length > 0 && selectedCount === keys.length}
                  indeterminate={selectedCount > 0 && selectedCount < keys.length}
                  onChange={(e) => onSelectedChange(new Set(e.target.checked ? keys : []))}
                />
              </th>
            ) : null}
            {expandable ? (
              <th
                scope="col"
                className={cx(styles.th, styles.expandCol)}
                data-pin={headExpandPin?.side}
                data-pin-edge={headExpandPin?.edge}
                style={fixedWidth(styleOf(headExpandPin), selectable ? 1 : 0)}
              >
                <VisuallyHidden>{expandColumnLabel}</VisuallyHidden>
              </th>
            ) : null}
            {laid.map((c, i) => {
              const active = sort?.column === c.id;
              const last = i === laid.length - 1;
              const width = widths[c.id];
              const pin = columnPin(c);
              const { min, max } = limits(c);
              return (
                <th
                  key={c.id}
                  scope="col"
                  data-align={c.align ?? (c.numeric ? 'end' : 'start')}
                  aria-sort={active ? (sort.direction === 'asc' ? 'ascending' : 'descending') : undefined}
                  data-pin={pin?.side}
                  data-pin-edge={pin?.edge}
                  data-sized={width !== undefined || undefined}
                  data-column={movable(c) ? c.id : undefined}
                  data-reorderable={movable(c) || undefined}
                  data-carried={carried === c.id || undefined}
                  className={cx(styles.th, c.className)}
                  style={fixedWidth(styleOf(pin, width, c.width), leads + i)}
                  onPointerDown={movable(c) ? (e) => pressHeader(c, e) : undefined}
                >
                  <span className={styles.headInner}>
                    {header(c, columns.indexOf(c))}
                    {last && columnMenu && hiddenList.length ? (
                      <Menu
                        align="end"
                        trigger={
                          <button
                            type="button"
                            className={styles.hiddenButton}
                            aria-label={columnMenu.hiddenColumns}
                          >
                            <Columns3 />+{hiddenList.length}
                          </button>
                        }
                      >
                        <MenuLabel>{columnMenu.hiddenColumns}</MenuLabel>
                        {hiddenList.map((h) => (
                          <MenuItem
                            key={h.id}
                            onSelect={() => {
                              const next = new Set(hidden);
                              next.delete(h.id);
                              setHidden(next);
                            }}
                          >
                            {nameOf(h)}
                          </MenuItem>
                        ))}
                        <MenuSeparator />
                        <MenuItem onSelect={() => setHidden(new Set())}>{columnMenu.showAll}</MenuItem>
                      </Menu>
                    ) : null}
                  </span>
                  {sizable(c) ? (
                    <span
                      role="separator"
                      aria-orientation="vertical"
                      aria-label={resizeLabel(nameOf(c))}
                      aria-valuemin={min}
                      aria-valuemax={Number.isFinite(max) ? max : undefined}
                      tabIndex={0}
                      className={styles.resizer}
                      data-edge={c.pin === 'end' ? 'start' : 'end'}
                      data-active={resizing === c.id || undefined}
                      onPointerDown={(e) => startResize(c, e)}
                      onPointerMove={moveResize}
                      onPointerUp={endResize}
                      onPointerCancel={endResize}
                      onLostPointerCapture={endResize}
                      onDoubleClick={() => resetWidth(c.id)}
                      onKeyDown={(e) => keyResize(c, e)}
                    />
                  ) : null}
                </th>
              );
            })}
            {filler ? (
              <th
                aria-hidden
                className={cx(styles.th, styles.filler)}
                style={fixedWidth(undefined, leads + laid.length)}
              />
            ) : null}
            {hasActions ? (
              <th
                scope="col"
                className={cx(styles.th, styles.actionsCol)}
                data-pin={actionsPin?.side}
                data-pin-edge={actionsPin?.edge}
                style={fixedWidth(styleOf(actionsPin), leads + laid.length + (filler ? 1 : 0))}
              >
                <VisuallyHidden>{rowActionsLabel}</VisuallyHidden>
              </th>
            ) : null}
          </tr>
        </thead>
        {virtualOn ? (
          <tbody className={styles.tbody}>{virtualRows()}</tbody>
        ) : grouped && showRows && ordered.length > 0 ? (
          bands.map((band, at) => (
            <tbody key={band.group} className={styles.tbody} data-group={band.group}>
              {band.group !== undefined ? groupRow(band, band.group, at) : null}
              {rowsOf(band)}
            </tbody>
          ))
        ) : (
          <tbody className={styles.tbody}>
            {loading
              ? Array.from({ length: 4 }, (_, i) => (
                  <tr key={i} className={styles.tr}>
                    {Array.from({ length: span }, (_, j) => (
                      <td key={j} className={styles.td}>
                        {j < leads + laid.length ? <Skeleton width={j === 0 ? '60%' : '40%'} /> : null}
                      </td>
                    ))}
                  </tr>
                ))
              : null}
            {!loading && failed ? (
              <tr className={cx(styles.tr, styles.errorRow)} data-state="error">
                <td className={styles.td} colSpan={span}>
                  <div
                    className={styles.errorBox}
                    role={typeof error === 'string' || typeof error === 'number' ? 'alert' : undefined}
                  >
                    {error}
                  </div>
                </td>
              </tr>
            ) : null}
            {showRows && ordered.length === 0 ? (
              <tr className={cx(styles.tr, styles.empty, 'empty')}>
                <td className={styles.td} colSpan={span}>
                  <div className={styles.emptyText}>{empty}</div>
                </td>
              </tr>
            ) : null}
            {showRows ? bands.map(rowsOf) : null}
          </tbody>
        )}
        {totals ? (
          <tfoot>
            <tr className={styles.summaryRow} aria-rowindex={virtualOn ? rowCount + 1 : undefined}>
              {selectable ? (
                <td
                  className={cx(styles.td, styles.check)}
                  data-pin={headCheckPin?.side}
                  data-pin-edge={headCheckPin?.edge}
                  style={styleOf(headCheckPin)}
                />
              ) : null}
              {expandable ? (
                <td
                  className={cx(styles.td, styles.expandCol)}
                  data-pin={headExpandPin?.side}
                  data-pin-edge={headExpandPin?.edge}
                  style={styleOf(headExpandPin)}
                />
              ) : null}
              {laid.map((c) => {
                const width = widths[c.id];
                const pin = columnPin(c);
                const total = totals[c.id];
                return (
                  <td
                    key={c.id}
                    data-align={c.align ?? (c.numeric ? 'end' : 'start')}
                    data-num={c.numeric || undefined}
                    data-nowrap={c.nowrap || undefined}
                    data-pin={pin?.side}
                    data-pin-edge={pin?.edge}
                    data-sized={width !== undefined || undefined}
                    className={cx(styles.td, c.className)}
                    style={styleOf(pin, width)}
                  >
                    {width !== undefined ? <div className={styles.clip}>{total}</div> : total}
                  </td>
                );
              })}
              {filler ? <td aria-hidden className={cx(styles.td, styles.filler)} /> : null}
              {hasActions ? (
                <td
                  className={cx(styles.td, styles.actionsCol)}
                  data-pin={actionsPin?.side}
                  data-pin-edge={actionsPin?.edge}
                  style={styleOf(actionsPin)}
                />
              ) : null}
            </tr>
          </tfoot>
        ) : null}
      </table>
    </div>
  );
}

/** A line under a table: how much is shown, what is selected, what to do with it. */
export function TableFooter({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cx(styles.footer, className)}>{children}</div>;
}

export function TableFooterStrong({ children }: { children: ReactNode }) {
  return <span className={styles.footerStrong}>{children}</span>;
}
