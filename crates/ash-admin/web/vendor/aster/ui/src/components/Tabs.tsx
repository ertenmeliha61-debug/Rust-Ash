import { ChevronDown, ChevronLeft, ChevronRight, Plus, X } from 'lucide-react';
import { Tabs as Primitive } from 'radix-ui';
import {
  createContext,
  type CSSProperties,
  type HTMLAttributes,
  type KeyboardEvent,
  type ReactNode,
  use,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import { useIndicator } from '../utils/useIndicator';
import { Menu, MenuItem } from './Menu';
import styles from './Tabs.module.css';

export interface TabItem<T extends string> {
  value: T;
  label: ReactNode;
  icon?: ReactNode;
  /** A number after the label. */
  count?: number;
  /** After the label: a `Badge`, a dot for something new. */
  badge?: ReactNode;
  /** What the tab shows. Leave it out when the panels are elsewhere on the page (`TabPanels`). */
  content?: ReactNode;
  disabled?: boolean;
  /** Among `closable` tabs: false for one that stays (a pinned document). */
  closable?: boolean;
  /** The tab's name where it must be a word (its close button), when the label is not text. */
  title?: string;
}

export interface TabsProps<T extends string> {
  items: readonly TabItem<T>[];
  value?: T;
  defaultValue?: T;
  onChange?: (value: T) => void;
  /** What the tabs are of, for screen readers. */
  label: string;
  className?: string;
  /**
   * `underline` (the default): a line under the chosen tab, for the parts of
   * a page. `pills`: the chosen tab is a pill, for views of one thing.
   * `enclosed`: the tabs in a track with a thumb, for documents and queries.
   */
  variant?: 'underline' | 'pills' | 'enclosed';
  /** `vertical`: a column of tabs beside what they show (a settings page). */
  orientation?: 'horizontal' | 'vertical';
  size?: 'sm' | 'md' | 'lg';
  /** The tabs share the whole width. */
  fitted?: boolean;
  /**
   * What happens to tabs that do not fit across: they `scroll` sideways
   * (fading at the ends, with small arrows), or the rest go into a "More"
   * `menu`. Without it they are yours to make fit.
   */
  overflow?: 'scroll' | 'menu';
  /** The words on the button of the tabs that did not fit. */
  moreLabel?: ReactNode;
  /** Every tab gets a close button (and closes at Delete); see `onClose`. */
  closable?: boolean;
  /**
   * Asked to close a tab: remove it from `items`. When it is the chosen one,
   * its neighbour has been chosen first (`onChange`).
   */
  onClose?: (value: T) => void;
  /** The name of a tab's close button, from the tab's. */
  closeLabel?: (name: string) => string;
  /** Adds a button after the tabs, to open one more. */
  onAdd?: () => void;
  addLabel?: string;
  /** A tab's content stays mounted (hidden) once it has been shown: it keeps its state. */
  keepMounted?: boolean;
  /** `manual`: arrow keys only move the focus; Enter or Space chooses. */
  activation?: 'automatic' | 'manual';
  /** The widest a tab may be, in pixels; a longer label is cut with an ellipsis. */
  maxTabWidth?: number;
  /**
   * Fixes the ids of tabs and panels (`{idBase}-tab-{value}`,
   * `{idBase}-panel-{value}`), so panels elsewhere on the page can be wired
   * to the tabs: give the same to `TabPanels`.
   */
  idBase?: string;
}

const tabId = (base: string, value: string) => `${base}-tab-${value}`;
const panelId = (base: string, value: string) => `${base}-panel-${value}`;

/**
 * Which tabs to show when not all fit: as many of the first as there is room
 * for beside the "More" button, and always the chosen one. Null when all fit.
 */
export function fitTabs(
  widths: readonly number[],
  gap: number,
  room: number,
  moreWidth: number,
  chosen: number,
): number[] | null {
  const total = widths.reduce((sum, w) => sum + w, 0) + gap * Math.max(0, widths.length - 1);
  if (total <= room + 0.5) return null;
  const available = room - moreWidth - gap;
  // the chosen tab's room is set aside until it is reached
  let reserve = chosen >= 0 ? (widths[chosen] ?? 0) + gap : 0;
  let used = 0;
  const fits: number[] = [];
  for (let i = 0; i < widths.length; i++) {
    const w = (widths[i] ?? 0) + gap;
    if (i === chosen) reserve = 0;
    else if (used + w + reserve > available + 0.5) break;
    fits.push(i);
    used += w;
  }
  if (chosen >= 0 && !fits.includes(chosen)) fits.push(chosen);
  return fits;
}

/** Scrolls a list of tabs sideways: to a place, or by a distance (smoothly, by its style sheet). */
function scrollSideways(el: HTMLElement, left: number, relative = false): void {
  if (relative && typeof el.scrollBy === 'function') el.scrollBy({ left });
  else if (!relative && typeof el.scrollTo === 'function') el.scrollTo({ left });
  else el.scrollLeft = relative ? el.scrollLeft + left : left;
}

const same = (a: readonly string[] | null, b: readonly string[] | null) =>
  a === b || (a !== null && b !== null && a.length === b.length && a.every((v, i) => v === b[i]));

/** Parts of one subject, one in view at a time. */
export function Tabs<T extends string>({
  items,
  value,
  defaultValue,
  onChange,
  label,
  className,
  variant = 'underline',
  orientation = 'horizontal',
  size = 'md',
  fitted,
  overflow,
  moreLabel = 'More',
  closable,
  onClose,
  closeLabel = (name) => `Close ${name}`,
  onAdd,
  addLabel = 'New tab',
  keepMounted,
  activation,
  maxTabWidth,
  idBase,
}: TabsProps<T>) {
  // the chosen tab, also when the tabs keep it themselves: the indicator follows it
  const [own, setOwn] = useState(defaultValue ?? items[0]?.value);
  const chosen = value ?? own;
  const vertical = orientation === 'vertical';
  // a column of tabs neither scrolls sideways nor has a "More"
  const mode = vertical ? undefined : overflow;
  const framed = !vertical && (mode !== undefined || onAdd !== undefined);

  // overflow="menu": the values of the tabs that fit, in the order shown (null: all)
  const [fits, setFits] = useState<readonly string[] | null>(null);
  const byValue = new Map(items.map((it) => [it.value as string, it]));
  const shown =
    mode === 'menu' && fits
      ? fits.map((v) => byValue.get(v)).filter((it): it is TabItem<T> => it !== undefined)
      : items;
  const rest = mode === 'menu' && fits ? items.filter((it) => !fits.includes(it.value)) : [];

  // keepMounted: the panels that have been shown
  const [visited, setVisited] = useState<readonly string[]>(chosen === undefined ? [] : [chosen]);
  if (keepMounted && chosen !== undefined && !visited.includes(chosen)) setVisited([...visited, chosen]);

  const list = useIndicator<HTMLDivElement>(
    '[data-state="active"]',
    `${chosen} ${items.length} ${variant} ${size} ${orientation} ${fitted} ${maxTabWidth} ${shown.map((it) => it.value).join('|')}`,
    vertical ? 'y' : 'x',
  );
  const frame = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const ruler = useRef<HTMLDivElement>(null);
  const triggers = useRef(new Map<string, HTMLElement>());

  // One press says a choice twice (the tab takes the focus, then is pressed): the second is not news.
  const said = useRef<string | undefined>(undefined);
  const select = (v: string) => {
    if (said.current === v) return;
    said.current = v;
    queueMicrotask(() => {
      said.current = undefined;
    });
    if (value === undefined) setOwn(v as T);
    onChange?.(v as T);
  };

  /** Closes a tab; its neighbour takes the focus it had, and its place if it was the chosen one. */
  const close = (v: T) => {
    const open = items.filter((it) => it.value === v || !it.disabled);
    const at = open.findIndex((it) => it.value === v);
    const next = open[at + 1] ?? open[at - 1];
    const target = next ? triggers.current.get(next.value) : undefined;
    const focused = !!triggers.current.get(v)?.parentElement?.contains(document.activeElement);
    let chose = false;
    if (focused && target) {
      target.focus(); // which also chooses it, unless choosing is manual
      chose = activation !== 'manual';
    }
    if (next && v === chosen && !chose) select(next.value);
    onClose?.(v);
  };

  /* overflow="scroll": which ends have more beyond them (attributes the style sheet reads) */
  const markEnds = useCallback(() => {
    const el = list.current;
    const box = scroller.current;
    if (!el || !box) return;
    const ends = {
      start: el.scrollLeft > 1,
      end: el.scrollWidth - el.scrollLeft - el.clientWidth > 1,
    };
    for (const side of ['start', 'end'] as const) {
      if (ends[side]) box.dataset[side] = 'true';
      else delete box.dataset[side];
    }
  }, [list]);
  useLayoutEffect(() => {
    if (mode === 'scroll') markEnds();
  });
  useEffect(() => {
    const el = list.current;
    if (mode !== 'scroll' || !el || typeof ResizeObserver === 'undefined') return;
    const resized = new ResizeObserver(markEnds);
    resized.observe(el);
    for (const child of Array.from(el.children)) resized.observe(child);
    return () => resized.disconnect();
  }, [mode, markEnds, list, items.length]);
  // the chosen tab comes into view, clear of the arrows
  useEffect(() => {
    const el = list.current;
    const tab = chosen === undefined ? undefined : triggers.current.get(chosen);
    if (mode !== 'scroll' || !el || !tab) return;
    const clear = 36;
    const from = Math.max(0, tab.offsetLeft - clear);
    const to = tab.offsetLeft + tab.offsetWidth + clear - el.clientWidth;
    const left = from < el.scrollLeft ? from : to > el.scrollLeft ? to : null;
    if (left !== null) scrollSideways(el, left);
  }, [mode, chosen, list]);
  const scrollBy = (direction: 1 | -1) => {
    const el = list.current;
    if (!el) return;
    scrollSideways(el, direction * Math.max(120, el.clientWidth * 0.7), true);
  };

  /* overflow="menu": measured on a hidden copy of every tab, so what is shown never changes the answer */
  const measure = useCallback(() => {
    const box = frame.current;
    const row = ruler.current;
    if (!box || !row) return;
    const cells = Array.from(row.querySelectorAll<HTMLElement>('[data-value]'));
    const style = getComputedStyle(row);
    const gap = parseFloat(style.columnGap) || 0;
    const inset = (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
    const more = row.querySelector<HTMLElement>('[data-more]')?.offsetWidth ?? 0;
    const add = box.querySelector<HTMLElement>('[data-add]')?.offsetWidth ?? 0;
    const room = box.clientWidth - inset - (add > 0 ? add + 8 : 0);
    const indexes = fitTabs(
      cells.map((c) => c.offsetWidth),
      gap,
      room,
      more + 8,
      cells.findIndex((c) => c.dataset.value === chosen),
    );
    const next = indexes ? indexes.map((i) => cells[i]?.dataset.value ?? '') : null;
    setFits((old) => (same(old, next) ? old : next));
  }, [chosen]);
  useLayoutEffect(() => {
    if (mode === 'menu') measure();
  });
  useEffect(() => {
    if (mode !== 'menu' || typeof ResizeObserver === 'undefined') return;
    const resized = new ResizeObserver(measure);
    if (frame.current) resized.observe(frame.current);
    // the ruler has no size of its own: its cells are what changes (a font arriving)
    for (const cell of Array.from(ruler.current?.children ?? [])) resized.observe(cell);
    return () => resized.disconnect();
  }, [mode, measure, items.length]);

  const nameOf = (it: TabItem<T>) => it.title ?? (typeof it.label === 'string' ? it.label : it.value);
  const inside = (it: TabItem<T>) => (
    <>
      {it.icon}
      {maxTabWidth !== undefined ? <span className={styles.label}>{it.label}</span> : it.label}
      {it.count !== undefined ? <span className={styles.count}>{it.count}</span> : null}
      {it.badge}
    </>
  );
  const wiring = (it: TabItem<T>) =>
    idBase !== undefined
      ? { id: tabId(idBase, it.value), 'aria-controls': panelId(idBase, it.value) }
      : it.content === undefined
        ? { 'aria-controls': undefined } // no panel of its own to point at
        : {};

  const tab = (it: TabItem<T>) => {
    const closes = !!closable && it.closable !== false;
    const trigger = (
      <Primitive.Trigger
        key={it.value}
        ref={(el) => {
          if (el) triggers.current.set(it.value, el);
          else triggers.current.delete(it.value);
        }}
        value={it.value}
        disabled={it.disabled}
        className={styles.trigger}
        data-closable={closes || undefined}
        {...wiring(it)}
        onKeyDown={
          closes
            ? (e: KeyboardEvent<HTMLButtonElement>) => {
                if (e.key !== 'Delete') return;
                e.preventDefault();
                close(it.value);
              }
            : undefined
        }
      >
        {inside(it)}
      </Primitive.Trigger>
    );
    if (!closable) return trigger;
    return (
      <span key={it.value} role="presentation" className={styles.tab}>
        {trigger}
        {closes ? (
          // out of the tab order: the keyboard closes a tab with Delete
          <button
            type="button"
            tabIndex={-1}
            aria-label={closeLabel(nameOf(it))}
            className={styles.close}
            onClick={() => close(it.value)}
          >
            <X aria-hidden />
          </button>
        ) : null}
      </span>
    );
  };

  const tablist = (
    <Primitive.List
      ref={list}
      className={styles.list}
      aria-label={label}
      data-variant={variant === 'underline' ? undefined : variant}
      data-size={size === 'md' ? undefined : size}
      data-fitted={fitted || undefined}
      data-overflow={mode}
      data-truncate={maxTabWidth !== undefined || undefined}
      style={maxTabWidth !== undefined ? ({ '--_max-tab': `${maxTabWidth}px` } as CSSProperties) : undefined}
      onScroll={mode === 'scroll' ? markEnds : undefined}
    >
      <span className={styles.indicator} aria-hidden />
      {shown.map(tab)}
    </Primitive.List>
  );

  return (
    <Primitive.Root
      value={chosen ?? ''}
      orientation={vertical ? 'vertical' : undefined}
      activationMode={activation}
      onValueChange={select}
      className={cx(vertical && styles.vertical, className) || undefined}
    >
      {framed ? (
        <div
          ref={frame}
          className={styles.frame}
          data-variant={variant}
          data-size={size}
          data-fitted={fitted || undefined}
        >
          <div ref={scroller} className={styles.scroller}>
            {tablist}
            {mode === 'scroll' ? (
              // for the pointer; the keyboard walks the tabs, and the chosen one scrolls into view
              <>
                <button
                  type="button"
                  tabIndex={-1}
                  aria-hidden
                  data-side="start"
                  className={styles.arrow}
                  onClick={() => scrollBy(-1)}
                >
                  <ChevronLeft />
                </button>
                <button
                  type="button"
                  tabIndex={-1}
                  aria-hidden
                  data-side="end"
                  className={styles.arrow}
                  onClick={() => scrollBy(1)}
                >
                  <ChevronRight />
                </button>
              </>
            ) : null}
          </div>
          <div className={styles.extras}>
            {rest.length > 0 ? (
              <Menu
                align="end"
                trigger={
                  <button type="button" className={styles.more}>
                    {moreLabel}
                    <ChevronDown aria-hidden />
                  </button>
                }
              >
                {rest.map((it) => (
                  <MenuItem
                    key={it.value}
                    icon={it.icon}
                    disabled={it.disabled}
                    trailing={it.count}
                    onSelect={() => select(it.value)}
                  >
                    {it.label}
                  </MenuItem>
                ))}
              </Menu>
            ) : null}
            {onAdd ? (
              <button
                type="button"
                data-add
                aria-label={addLabel}
                title={addLabel}
                className={styles.add}
                onClick={onAdd}
              >
                <Plus aria-hidden />
              </button>
            ) : null}
          </div>
          {mode === 'menu' ? (
            <div
              ref={ruler}
              aria-hidden
              className={cx(styles.list, styles.ruler)}
              data-variant={variant === 'underline' ? undefined : variant}
              data-size={size === 'md' ? undefined : size}
              data-truncate={maxTabWidth !== undefined || undefined}
              style={
                maxTabWidth !== undefined
                  ? ({ '--_max-tab': `${maxTabWidth}px` } as CSSProperties)
                  : undefined
              }
            >
              {items.map((it) => (
                <span
                  key={it.value}
                  data-value={it.value}
                  data-closable={(!!closable && it.closable !== false) || undefined}
                  className={styles.trigger}
                >
                  {inside(it)}
                </span>
              ))}
              <span data-more className={styles.more}>
                {moreLabel}
                <ChevronDown />
              </span>
            </div>
          ) : null}
        </div>
      ) : (
        tablist
      )}
      {items.map((it) =>
        it.content === undefined ? null : (
          <Primitive.Content
            key={it.value}
            value={it.value}
            className={cx(styles.content)}
            {...(keepMounted && visited.includes(it.value)
              ? { forceMount: true as const, hidden: it.value !== chosen }
              : {})}
            {...(idBase !== undefined
              ? { id: panelId(idBase, it.value), 'aria-labelledby': tabId(idBase, it.value) }
              : {})}
          >
            {it.content}
          </Primitive.Content>
        ),
      )}
    </Primitive.Root>
  );
}

interface TabPanelsContextValue {
  idBase: string;
  value: string | undefined;
  keepMounted: boolean;
}

const TabPanelsContext = createContext<TabPanelsContextValue | null>(null);

export interface TabPanelsProps {
  /** The `idBase` of the `Tabs` these panels belong to. */
  idBase: string;
  /** The chosen tab: the same value the `Tabs` have. */
  value: string | undefined;
  /** Panels stay mounted (hidden) once they have been shown: they keep their state. */
  keepMounted?: boolean;
  children: ReactNode;
}

/**
 * The panels of `Tabs` that are somewhere else on the page (the tabs in a
 * page's header, the panels under it): wired to the tabs by ids, so the two
 * read as one to a screen reader. A panel is rendered when its tab is first
 * chosen.
 */
export function TabPanels({ idBase, value, keepMounted = false, children }: TabPanelsProps) {
  return <TabPanelsContext value={{ idBase, value, keepMounted }}>{children}</TabPanelsContext>;
}

export interface TabPanelProps extends HTMLAttributes<HTMLDivElement> {
  /** The value of the tab it belongs to. */
  value: string;
  /** Overrides the `keepMounted` of its `TabPanels`. */
  keepMounted?: boolean;
}

/** One panel inside `TabPanels`. */
export function TabPanel({ value, keepMounted, className, children, ...rest }: TabPanelProps) {
  const panels = use(TabPanelsContext);
  const active = panels?.value === value;
  const keep = keepMounted ?? panels?.keepMounted ?? false;
  const [shownOnce, setShownOnce] = useState(active);
  if (active && !shownOnce) setShownOnce(true);
  if (!panels || (!active && !(keep && shownOnce))) return null;
  return (
    <div
      tabIndex={0}
      {...rest}
      role="tabpanel"
      id={panelId(panels.idBase, value)}
      aria-labelledby={tabId(panels.idBase, value)}
      hidden={!active}
      data-state={active ? 'active' : 'inactive'}
      className={cx(styles.panel, className)}
    >
      {children}
    </div>
  );
}
