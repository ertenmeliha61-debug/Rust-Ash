import { Check, ChevronRight, ChevronsDownUp, ChevronsUpDown, Copy, Link } from 'lucide-react';
import {
  type CSSProperties,
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import { IconButton } from './IconButton';
import styles from './JsonView.module.css';
import { VisuallyHidden } from './Text';

type Kind = 'object' | 'array' | 'string' | 'number' | 'boolean' | 'null';

interface Node {
  /** A JSON pointer to the node ('' is the root). */
  id: string;
  /** The path to show and copy: `spec.ports[0].name`. */
  path: string;
  /** The key or index; null for a root without a label. */
  name: string | number | null;
  value: unknown;
  kind: Kind;
  /** How many children a container has. */
  size: number;
  level: number;
  parent: string | null;
  pos: number;
  setSize: number;
}

function kindOf(v: unknown): Kind {
  if (v === null || v === undefined) return 'null';
  if (Array.isArray(v)) return 'array';
  if (v instanceof Date) return 'string';
  switch (typeof v) {
    case 'number':
    case 'bigint':
      return 'number';
    case 'boolean':
      return 'boolean';
    case 'object':
      return 'object';
    default:
      return 'string';
  }
}

function children(v: unknown): [string | number, unknown][] {
  if (Array.isArray(v)) return v.map((x, i) => [i, x]);
  if (v !== null && typeof v === 'object' && !(v instanceof Date)) return Object.entries(v);
  return [];
}

const IDENT = /^[A-Za-z_$][\w$]*$/;

/** The path of a child, written as in JS source: `a.b[0]["c-d"]`. */
export function jsonPath(parent: string, key: string | number): string {
  if (typeof key === 'number') return `${parent}[${key}]`;
  if (IDENT.test(key)) return parent ? `${parent}.${key}` : key;
  return `${parent}[${JSON.stringify(key)}]`;
}

const pointer = (parent: string, key: string | number) =>
  `${parent}/${String(key).replaceAll('~', '~0').replaceAll('/', '~1')}`;

function textOf(v: unknown): string {
  if (v instanceof Date) return v.toISOString();
  if (v === undefined) return 'undefined';
  return String(v);
}

/** The value as text to copy: a string as it is, anything else as JSON. */
function toClipboard(v: unknown): string {
  if (typeof v === 'string') return v;
  return JSON.stringify(v, (_, x: unknown) => (typeof x === 'bigint' ? x.toString() : x), 2) ?? textOf(v);
}

function build(value: unknown, open: ReadonlySet<string>, rootLabel: string | undefined): Node[] {
  const rows: Node[] = [];
  const visit = (
    name: string | number | null,
    v: unknown,
    id: string,
    path: string,
    level: number,
    parent: string | null,
    pos: number,
    setSize: number,
  ) => {
    const kind = kindOf(v);
    const kids = children(v);
    rows.push({ id, path, name, value: v, kind, size: kids.length, level, parent, pos, setSize });
    if (kids.length > 0 && open.has(id)) visitAll(kids, id, path, level + 1);
  };
  const visitAll = (
    kids: [string | number, unknown][],
    parentId: string | null,
    parentPath: string,
    level: number,
  ) =>
    kids.forEach(([k, c], i) =>
      visit(k, c, pointer(parentId ?? '', k), jsonPath(parentPath, k), level, parentId, i + 1, kids.length),
    );
  const top = children(value);
  if (rootLabel !== undefined || top.length === 0) visit(rootLabel ?? null, value, '', '', 1, null, 1, 1);
  else visitAll(top, null, '', 1);
  return rows;
}

/** The ids of every container that has something in it, down to `depth` levels (all without it). */
function containers(value: unknown, showRoot: boolean, depth = Infinity): Set<string> {
  const ids = new Set<string>();
  const walk = (v: unknown, id: string, level: number) => {
    const kids = children(v);
    if (kids.length === 0 || level > depth) return;
    ids.add(id);
    for (const [k, c] of kids) walk(c, pointer(id, k), level + 1);
  };
  if (showRoot) walk(value, '', 1);
  else for (const [k, c] of children(value)) walk(c, pointer('', k), 1);
  return ids;
}

export interface JsonViewProps {
  /** The value: what `JSON.parse` returns (bigints and dates are shown as such too). */
  value: unknown;
  /** What the tree shows, for screen readers. */
  label?: string;
  /** Shows the value itself as the first row, named so; without it, its members are the top rows. */
  rootLabel?: string;
  /** How many levels are open at first (default 1; 0 shows the top rows closed). */
  expandDepth?: number;
  /** Strings longer than this are cut, with a button to show the rest (default 120). */
  truncateAt?: number;
  /** The bar above the tree: a title, expand and collapse all, copy (default: shown). */
  toolbar?: boolean;
  /** At the start of the toolbar. */
  title?: ReactNode;
  /** The tree scrolls beyond this height. */
  maxHeight?: number | string;
  /** `boxed`: a sunken box of its own; `bare`: no box, to sit in one. */
  variant?: 'boxed' | 'bare';
  expandAllLabel?: string;
  collapseAllLabel?: string;
  copyLabel?: string;
  copiedLabel?: string;
  copyValueLabel?: string;
  copyPathLabel?: string;
  /** How a container's size reads: "4 keys", "1 item". */
  countLabel?: (count: number, kind: 'object' | 'array') => string;
  /** The button that shows the rest of a long string: "+212 more". */
  moreLabel?: (hidden: number) => string;
  lessLabel?: string;
  className?: string;
}

const defaultCount = (n: number, kind: 'object' | 'array') =>
  kind === 'array' ? `${n} ${n === 1 ? 'item' : 'items'}` : `${n} ${n === 1 ? 'key' : 'keys'}`;

/**
 * A JSON value as a tree to read and walk: objects and arrays open and
 * close (arrows, Enter, `*` for siblings), values are coloured by type, long
 * strings are cut, and any part can be copied, as a value or as its path.
 */
export function JsonView({
  value,
  label = 'JSON',
  rootLabel,
  expandDepth = 1,
  truncateAt = 120,
  toolbar = true,
  title,
  maxHeight,
  variant = 'boxed',
  expandAllLabel = 'Expand all',
  collapseAllLabel = 'Collapse all',
  copyLabel = 'Copy JSON',
  copiedLabel = 'Copied',
  copyValueLabel = 'Copy value',
  copyPathLabel = 'Copy path',
  countLabel = defaultCount,
  moreLabel = (n) => `+${n.toLocaleString('en')} more`,
  lessLabel = 'less',
  className,
}: JsonViewProps) {
  const showRoot = rootLabel !== undefined;
  const tree = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState<ReadonlySet<string>>(() => containers(value, showRoot, expandDepth));
  const [full, setFull] = useState<ReadonlySet<string>>(new Set());
  const [focusId, setFocusId] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const refocus = useRef(false);

  const rows = useMemo(() => build(value, open, rootLabel), [value, open, rootLabel]);
  const every = useMemo(() => containers(value, showRoot), [value, showRoot]);

  // The row in the tab order: the one last focused, or (when it was hidden
  // by closing its parent) its nearest shown ancestor, or the first.
  const current = useMemo(() => {
    const ids = new Set(rows.map((r) => r.id));
    let id = focusId;
    while (id !== null && !ids.has(id)) id = id.length > 0 ? id.slice(0, id.lastIndexOf('/')) : null;
    return id ?? rows[0]?.id ?? null;
  }, [rows, focusId]);

  useEffect(() => {
    if (!refocus.current || current === null) return;
    refocus.current = false;
    const items = tree.current?.querySelectorAll<HTMLElement>('[role="treeitem"]') ?? [];
    Array.from(items)
      .find((el) => el.dataset.id === current)
      ?.focus();
  }, [current]);

  useEffect(() => {
    if (copied === null) return;
    const t = setTimeout(() => setCopied(null), 1600);
    return () => clearTimeout(t);
  }, [copied]);

  const copy = (text: string, what: string) => {
    void navigator.clipboard?.writeText(text).then(
      () => setCopied(what),
      () => undefined,
    );
  };
  const toggle = (id: string) =>
    setOpen((s) => {
      const next = new Set(s);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const toggleFull = (id: string) =>
    setFull((s) => {
      const next = new Set(s);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const expandable = (r: Node) => (r.kind === 'object' || r.kind === 'array') && r.size > 0;
  const cut = (r: Node) => r.kind === 'string' && textOf(r.value).length > truncateAt;

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if ((e.target as HTMLElement).getAttribute('role') !== 'treeitem') return;
    const at = rows.findIndex((r) => r.id === current);
    const row = rows[at];
    if (!row) return;
    const move = (i: number) => {
      e.preventDefault();
      const to = rows[Math.max(0, Math.min(rows.length - 1, i))];
      if (!to) return;
      refocus.current = true;
      setFocusId(to.id);
    };
    switch (e.key) {
      case 'ArrowDown':
        return move(at + 1);
      case 'ArrowUp':
        return move(at - 1);
      case 'Home':
        return move(0);
      case 'End':
        return move(rows.length - 1);
      case 'ArrowRight':
        if (!expandable(row)) return;
        e.preventDefault();
        if (!open.has(row.id)) toggle(row.id);
        else move(at + 1);
        return;
      case 'ArrowLeft':
        e.preventDefault();
        if (expandable(row) && open.has(row.id)) toggle(row.id);
        else if (row.parent !== null) {
          const up = rows.findIndex((r) => r.id === row.parent);
          if (up >= 0) move(up);
        }
        return;
      case 'Enter':
      case ' ':
        e.preventDefault();
        if (expandable(row)) toggle(row.id);
        else if (cut(row)) toggleFull(row.id);
        return;
      case '*': {
        e.preventDefault();
        const siblings = rows.filter((r) => r.parent === row.parent && expandable(r)).map((r) => r.id);
        setOpen((s) => new Set([...s, ...siblings]));
        return;
      }
      case 'c':
      case 'C':
        if ((e.metaKey || e.ctrlKey) && !window.getSelection()?.toString()) {
          e.preventDefault();
          copy(toClipboard(row.value), `value:${row.id}`);
        }
    }
  };

  const describe = (r: Node) => {
    const name = r.name === null ? '' : `${r.name}: `;
    if (r.kind === 'object' || r.kind === 'array') return name + countLabel(r.size, r.kind);
    if (r.kind === 'string') return `${name}"${textOf(r.value)}"`;
    return name + textOf(r.value);
  };

  const renderValue = (r: Node) => {
    if (r.kind === 'object' || r.kind === 'array') {
      const [o, c] = r.kind === 'array' ? ['[', ']'] : ['{', '}'];
      return (
        <span className={styles.summary}>
          {o}
          {r.size > 0 ? <span className={styles.count}>{countLabel(r.size, r.kind)}</span> : null}
          {c}
        </span>
      );
    }
    const text = textOf(r.value);
    if (r.kind !== 'string') {
      return (
        <span className={styles.value} data-kind={r.kind}>
          {text}
        </span>
      );
    }
    const long = text.length > truncateAt;
    const whole = !long || full.has(r.id);
    return (
      <>
        <span className={styles.value} data-kind="string" data-whole={(long && whole) || undefined}>
          <span className={styles.quote}>&quot;</span>
          {whole ? text : text.slice(0, truncateAt)}
          {whole ? <span className={styles.quote}>&quot;</span> : '…'}
        </span>
        {long ? (
          <button
            type="button"
            tabIndex={-1}
            className={styles.more}
            onClick={(e) => {
              e.stopPropagation();
              toggleFull(r.id);
            }}
          >
            {whole ? lessLabel : moreLabel(text.length - truncateAt)}
          </button>
        ) : null}
      </>
    );
  };

  const allOpen = every.size > 0 && [...every].every((id) => open.has(id));
  const style = (
    maxHeight !== undefined
      ? { '--_max': typeof maxHeight === 'number' ? `${maxHeight}px` : maxHeight }
      : undefined
  ) as CSSProperties | undefined;

  return (
    <div data-variant={variant} className={cx(styles.root, className)}>
      {toolbar ? (
        <div className={styles.toolbar}>
          <div className={styles.title}>{title}</div>
          <IconButton
            size="sm"
            label={expandAllLabel}
            icon={<ChevronsUpDown />}
            disabled={allOpen || every.size === 0}
            onClick={() => setOpen(new Set(every))}
          />
          <IconButton
            size="sm"
            label={collapseAllLabel}
            icon={<ChevronsDownUp />}
            disabled={open.size === 0}
            onClick={() => setOpen(new Set())}
          />
          <IconButton
            size="sm"
            label={copied === 'all' ? copiedLabel : copyLabel}
            icon={copied === 'all' ? <Check /> : <Copy />}
            onClick={() => copy(toClipboard(value), 'all')}
          />
        </div>
      ) : null}
      <div
        ref={tree}
        role="tree"
        aria-label={label}
        className={styles.tree}
        style={style}
        onKeyDown={onKeyDown}
      >
        {rows.map((r) => {
          const isOpen = expandable(r) ? open.has(r.id) : undefined;
          return (
            <div
              key={r.id}
              role="treeitem"
              aria-level={r.level}
              aria-setsize={r.setSize}
              aria-posinset={r.pos}
              aria-expanded={isOpen}
              aria-label={describe(r)}
              tabIndex={r.id === current ? 0 : -1}
              data-id={r.id}
              className={styles.row}
              style={{ '--depth': r.level - 1 } as CSSProperties}
              onFocus={() => setFocusId(r.id)}
              onClick={() => {
                if (expandable(r)) toggle(r.id);
              }}
            >
              <span className={styles.chevron} data-open={isOpen} aria-hidden>
                {isOpen !== undefined ? <ChevronRight /> : null}
              </span>
              <span className={styles.line}>
                {r.name !== null ? (
                  <span className={styles.key} data-index={typeof r.name === 'number' || undefined}>
                    {r.name}
                    {expandable(r) ? null : <span className={styles.colon}>:</span>}
                  </span>
                ) : null}
                {renderValue(r)}
              </span>
              <span className={styles.rowTools}>
                {r.path ? (
                  <button
                    type="button"
                    tabIndex={-1}
                    className={styles.rowTool}
                    aria-label={`${copyPathLabel}: ${r.path}`}
                    title={`${copyPathLabel}: ${r.path}`}
                    data-done={copied === `path:${r.id}` || undefined}
                    onClick={(e) => {
                      e.stopPropagation();
                      copy(r.path, `path:${r.id}`);
                    }}
                  >
                    {copied === `path:${r.id}` ? <Check /> : <Link />}
                  </button>
                ) : null}
                <button
                  type="button"
                  tabIndex={-1}
                  className={styles.rowTool}
                  aria-label={copyValueLabel}
                  title={copyValueLabel}
                  data-done={copied === `value:${r.id}` || undefined}
                  onClick={(e) => {
                    e.stopPropagation();
                    copy(toClipboard(r.value), `value:${r.id}`);
                  }}
                >
                  {copied === `value:${r.id}` ? <Check /> : <Copy />}
                </button>
              </span>
            </div>
          );
        })}
      </div>
      <VisuallyHidden role="status">{copied !== null ? copiedLabel : ''}</VisuallyHidden>
    </div>
  );
}
