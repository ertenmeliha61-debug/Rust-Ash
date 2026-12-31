import {
  type HTMLAttributes,
  type Key,
  type ReactNode,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { flushSync } from 'react-dom';

import { cx } from '../utils/cx';
import styles from './OverflowList.module.css';

const INDICATOR_KEY = '\u0000overflow';
const PROBE_KEY = '\u0000probe';

const same = (a: readonly unknown[], b: readonly unknown[]) =>
  a.length === b.length && a.every((v, i) => Object.is(v, b[i]));

interface FitState<T> {
  deps: readonly unknown[];
  measuring: boolean;
  fit: T | undefined;
}

/**
 * Fits a row to the width it has, by measuring it. While `measuring` is
 * true the caller renders everything (and whatever else it must measure);
 * `measure` then reads that layout and returns the answer, which the caller
 * renders instead. Both renders happen before the browser paints, so
 * nothing is seen to jump. It measures again when one of `deps` changes, when the
 * box changes width (not when it changes because of its own answer), when
 * the window is resized and when fonts arrive. Without `ResizeObserver`, or
 * while the box has no width (hidden), it does not measure: `fit` is
 * undefined and the caller shows everything.
 */
export function useOverflowFit<T>(
  box: RefObject<HTMLElement | null>,
  deps: readonly unknown[],
  measure: () => T,
  enabled = true,
): { measuring: boolean; fit: T | undefined } {
  const able = enabled && typeof ResizeObserver !== 'undefined';
  const [state, setState] = useState<FitState<T>>({ deps, measuring: true, fit: undefined });
  let current = state;
  if (able && !same(state.deps, deps)) {
    // what is shown changed: measure it again before it is painted
    current = { deps, measuring: true, fit: state.fit };
    setState(current);
  }
  const latest = useRef(measure);
  // the width the box settled at with the last answer: its own echo is not news
  const settled = useRef<number | null>(null);
  const answered = useRef(false);

  // after a render: measure it; note the width an answer settled at; or,
  // when the width has changed since (in the same render as the row's own), measure again
  const settle = (measuring: boolean) => {
    const el = box.current;
    if (!able || !el) return;
    if (measuring) {
      // a box that is not laid out (hidden, or no layout at all) shows everything until it is
      const fit = el.clientWidth > 0 ? latest.current() : undefined;
      answered.current = true;
      setState((s) => ({ ...s, measuring: false, fit }));
      return;
    }
    const width = el.getBoundingClientRect().width;
    if (answered.current || settled.current === null) {
      answered.current = false;
      settled.current = width;
    } else if (Math.abs(width - settled.current) >= 0.5) {
      setState((s) => (s.measuring ? s : { ...s, measuring: true }));
    }
  };
  useLayoutEffect(() => {
    latest.current = measure;
    settle(current.measuring);
  });

  useEffect(() => {
    const el = box.current;
    if (!able || !el) return;
    const again = () => flushSync(() => setState((s) => (s.measuring ? s : { ...s, measuring: true })));
    const resized = new ResizeObserver(() => {
      const width = el.getBoundingClientRect().width;
      if (settled.current !== null && Math.abs(width - settled.current) < 0.5) return;
      again();
    });
    resized.observe(el);
    window.addEventListener('resize', again);
    const fonts = typeof document !== 'undefined' ? document.fonts : undefined;
    fonts?.addEventListener?.('loadingdone', again);
    return () => {
      resized.disconnect();
      window.removeEventListener('resize', again);
      fonts?.removeEventListener?.('loadingdone', again);
    };
  }, [able, box]);

  return able
    ? { measuring: current.measuring, fit: current.measuring ? undefined : current.fit }
    : { measuring: false, fit: undefined };
}

/**
 * How many items to hide so the rest fit: `order` lists the items that may
 * go, the first to go first; the ones not in it always stay. Hidden items
 * are stood for by an indicator `indicator` wide. At most `maxVisible` and
 * at least `minVisible` items are shown (the second wins).
 */
export function countHidden(
  widths: readonly number[],
  gap: number,
  room: number,
  indicator: number,
  order: readonly number[],
  minVisible = 0,
  maxVisible = Infinity,
): number {
  const n = widths.length;
  let visible = n;
  let total = widths.reduce((sum, w) => sum + w, 0) + gap * Math.max(0, n - 1);
  let hidden = 0;
  const fits = () =>
    (hidden === 0 ? total : total + (visible > 0 ? gap : 0) + indicator) <= room + 0.5 &&
    visible <= maxVisible;
  for (const i of order) {
    if (fits() || visible - 1 < minVisible) break;
    total -= (widths[i] ?? 0) + (visible > 1 ? gap : 0);
    visible -= 1;
    hidden += 1;
  }
  return hidden;
}

export interface OverflowListProps<T> extends Omit<HTMLAttributes<HTMLElement>, 'children'> {
  items: readonly T[];
  /** One item, as it stands in the row. */
  renderItem: (item: T, index: number) => ReactNode;
  /**
   * What stands for the items that did not fit (a "More" menu, a "+N"),
   * given them in their order. Not rendered while everything fits.
   */
  overflowRenderer: (hidden: readonly T[]) => ReactNode;
  /** The key of an item (its index when not given). */
  getKey?: (item: T, index: number) => Key;
  /** The end that gives way first: `end` hides the last items first, `start` the first ones. */
  collapseFrom?: 'start' | 'end';
  /** The fewest items shown, however narrow the row (they then run past its end). */
  minVisible?: number;
  /** The most items shown, however wide the row. */
  maxVisible?: number;
  /** Items that stay whatever the room: the chosen one, the page one is on. */
  alwaysVisible?: (item: T, index: number) => boolean;
  /** Told the items that do not fit, whenever they change. */
  onOverflow?: (hidden: readonly T[]) => void;
  /** `ul` or `ol` for a list (each item is then an `li`). */
  as?: 'div' | 'ul' | 'ol';
}

/**
 * A row of items that keeps to one line: it measures them and hands the
 * ones that do not fit to `overflowRenderer`, which stands for them where
 * they would have been. It takes the whole width it is given. Where the
 * width cannot be measured (no `ResizeObserver`) every item is shown.
 */
export function OverflowList<T>({
  items,
  renderItem,
  overflowRenderer,
  getKey,
  collapseFrom = 'end',
  minVisible = 0,
  maxVisible,
  alwaysVisible,
  onOverflow,
  as = 'div',
  className,
  ...rest
}: OverflowListProps<T>) {
  const box = useRef<HTMLElement | null>(null);
  const keyOf = (item: T, i: number): Key => getKey?.(item, i) ?? i;
  // the items that may go, the first to go first
  const order: number[] = [];
  for (let i = 0; i < items.length; i++) {
    const item = items[i] as T;
    if (!alwaysVisible?.(item, i)) order.push(i);
  }
  if (collapseFrom === 'end') order.reverse();

  const { measuring, fit } = useOverflowFit(box, [items, order.join(), minVisible, maxVisible], () => {
    const el = box.current;
    if (!el) return 0;
    const cells = Array.from(el.children) as HTMLElement[];
    const widths = cells
      .filter((c) => c.dataset.overflowItem !== undefined)
      .map((c) => c.getBoundingClientRect().width);
    const probe = cells.find((c) => c.dataset.overflowProbe !== undefined);
    const style = getComputedStyle(el);
    const gap = parseFloat(style.columnGap) || 0;
    const room =
      el.clientWidth - (parseFloat(style.paddingLeft) || 0) - (parseFloat(style.paddingRight) || 0);
    return countHidden(
      widths,
      gap,
      room,
      probe?.getBoundingClientRect().width ?? 0,
      order,
      minVisible,
      maxVisible,
    );
  });

  // what is hidden: by the measure, or (until there is one) by maxVisible alone
  const count = measuring
    ? 0
    : (fit ??
      (maxVisible !== undefined ? Math.max(0, Math.min(order.length, items.length - maxVisible)) : 0));
  const gone = new Set(order.slice(0, count));
  const hidden: T[] = [];
  const hiddenKeys: string[] = [];
  items.forEach((item, i) => {
    if (!gone.has(i)) return;
    hidden.push(item);
    hiddenKeys.push(String(keyOf(item, i)));
  });
  // the indicator stands where the hidden items were: after the last item shown
  // before the last hidden one (end), before the first shown after the first one (start)
  let anchor: number | null = null;
  if (gone.size > 0) {
    const sorted = [...gone].sort((a, b) => a - b);
    if (collapseFrom === 'end') {
      const last = sorted[sorted.length - 1] ?? 0;
      anchor = -1;
      for (let i = 0; i < last; i++) if (!gone.has(i)) anchor = i;
    } else {
      const first = sorted[0] ?? 0;
      anchor = items.length;
      for (let i = items.length - 1; i > first; i--) if (!gone.has(i)) anchor = i;
    }
  }

  const Cell = as === 'div' ? 'div' : 'li';
  const indicator = (
    <Cell key={INDICATOR_KEY} className={styles.overflow} data-overflow-indicator="">
      {overflowRenderer(hidden)}
    </Cell>
  );
  const cells: ReactNode[] = [];
  if (anchor === -1 && collapseFrom === 'end') cells.push(indicator);
  items.forEach((item, i) => {
    if (collapseFrom === 'start' && anchor === i) cells.push(indicator);
    if (!gone.has(i)) {
      cells.push(
        <Cell key={keyOf(item, i)} className={styles.item} data-overflow-item="">
          {renderItem(item, i)}
        </Cell>,
      );
    }
    if (collapseFrom === 'end' && anchor === i) cells.push(indicator);
  });
  if (collapseFrom === 'start' && anchor === items.length) cells.push(indicator);
  if (measuring && order.length > 0) {
    // the indicator as it would be with everything that may go gone: its room is set aside
    cells.push(
      <Cell key={PROBE_KEY} className={styles.overflow} data-overflow-probe="" aria-hidden inert>
        {overflowRenderer(order.map((i) => items[i] as T))}
      </Cell>,
    );
  }

  // told when what is hidden changes (not of the first answer, when nothing is)
  const said = useRef('');
  const signature = hiddenKeys.join('\u0001');
  const tell = useRef(onOverflow);
  useEffect(() => {
    tell.current = onOverflow;
    if (measuring || said.current === signature) return;
    said.current = signature;
    tell.current?.(hidden);
  });

  const setBox = (node: HTMLElement | null) => {
    box.current = node;
  };
  const props = { ...rest, className: cx(styles.root, className), 'data-measuring': measuring || undefined };
  if (as === 'ul') {
    return (
      <ul {...props} ref={setBox}>
        {cells}
      </ul>
    );
  }
  if (as === 'ol') {
    return (
      <ol {...props} ref={setBox}>
        {cells}
      </ol>
    );
  }
  return (
    <div {...props} ref={setBox}>
      {cells}
    </div>
  );
}
