import {
  type CSSProperties,
  type ElementType,
  type HTMLAttributes,
  type Ref,
  type RefObject,
  useEffect,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import styles from './Sticky.module.css';

/**
 * scrollParent finds what an element scrolls in: its nearest ancestor that
 * scrolls down, or null when that is the window.
 */
export function scrollParent(el: Element | null): HTMLElement | null {
  for (let node = el?.parentElement ?? null; node; node = node.parentElement) {
    if (node === document.body || node === document.documentElement) return null;
    const { overflowY } = getComputedStyle(node);
    if (overflowY === 'auto' || overflowY === 'scroll' || overflowY === 'overlay') return node;
  }
  return null;
}

/** Whether there is anything scrolled away past an edge of `root` (the window when null). */
function scrolledPast(root: HTMLElement | null, edge: 'top' | 'bottom'): boolean {
  const page = document.documentElement;
  if (edge === 'top') return (root ? root.scrollTop : window.scrollY) > 0;
  return root
    ? root.scrollHeight - root.scrollTop - root.clientHeight > 1
    : page.scrollHeight - window.scrollY - window.innerHeight > 1;
}

/**
 * useStuck tells when something sticky is stuck. Put the returned ref on a
 * sentinel inside the sticky element (`StickySentinel`): it sits just
 * outside the edge the element sticks to, so it leaves what the element
 * scrolls in exactly when the element is held at that edge. Then, while
 * anything is scrolled away past that edge, the element is stuck. Without
 * IntersectionObserver it never says so.
 */
export function useStuck<T extends HTMLElement = HTMLSpanElement>(
  edge: 'top' | 'bottom' = 'top',
  onChange?: (stuck: boolean) => void,
): [sentinel: RefObject<T | null>, stuck: boolean] {
  const sentinel = useRef<T>(null);
  const [stuck, setStuck] = useState(false);
  const changed = useRef(onChange);
  useEffect(() => {
    changed.current = onChange;
  }, [onChange]);
  useEffect(() => {
    const el = sentinel.current;
    if (!el || typeof IntersectionObserver === 'undefined') return;
    // what the sticky element scrolls in: not the element itself, should it scroll too
    const root = scrollParent(el.parentElement);
    const scroller: HTMLElement | Window = root ?? window;
    let held = false; // the element is at its edge: the sentinel is out, past it
    let last = false;
    const report = () => {
      const next = held && scrolledPast(root, edge);
      if (next === last) return;
      last = next;
      setStuck(next);
      changed.current?.(next);
    };
    const observer = new IntersectionObserver(
      (entries) => {
        const entry = entries[entries.length - 1];
        if (!entry) return;
        const box = entry.boundingClientRect;
        const bounds = entry.rootBounds;
        const past =
          edge === 'top'
            ? box.bottom <= (bounds?.top ?? 0) + 0.5
            : box.top >= (bounds?.bottom ?? window.innerHeight) - 0.5;
        const now = !entry.isIntersecting && past;
        if (now !== held) {
          held = now;
          // An element that starts at its edge is held before anything has
          // scrolled: only the scrolling tells the two apart.
          if (held) scroller.addEventListener('scroll', report, { passive: true });
          else scroller.removeEventListener('scroll', report);
        }
        report();
      },
      { root, threshold: 0 },
    );
    observer.observe(el);
    return () => {
      observer.disconnect();
      scroller.removeEventListener('scroll', report);
    };
  }, [edge]);
  return [sentinel, stuck];
}

const length = (v: number | string) => (typeof v === 'number' ? `${v}px` : v);

/**
 * The sentinel `useStuck` watches: an invisible point just outside the edge
 * of the sticky element it is put in (which must not clip what overflows it).
 */
export function StickySentinel({
  edge = 'top',
  ref,
}: {
  edge?: 'top' | 'bottom';
  ref: Ref<HTMLSpanElement>;
}) {
  return <span ref={ref} aria-hidden data-edge={edge} className={styles.sentinel} />;
}

export interface StickyProps extends HTMLAttributes<HTMLElement> {
  /** How far from the top of what it scrolls in it stays: pixels or any CSS length (0 when neither edge is given). */
  top?: number | string;
  /** Stays at the bottom instead: how far from it. */
  bottom?: number | string;
  /**
   * Drawn only while it is stuck: a hairline along the edge the content
   * passes under (`line`, or `true`), or the shadow of something that floats (`drop`).
   */
  shadow?: boolean | 'line' | 'drop';
  /** `plain`: its ground is yours to give. `glass`: translucent and blurred while it is stuck. */
  variant?: 'plain' | 'glass';
  /** Told when it sticks and when it lets go. */
  onStuckChange?: (stuck: boolean) => void;
  /** The element it is: a `div` when not given. */
  as?: ElementType;
  ref?: Ref<HTMLElement>;
}

/**
 * Something that stays in view while what is around it scrolls: a table's
 * toolbar, a form's actions. It has `data-stuck` while it is stuck, so it
 * can look different only then; `shadow` and `glass` are two such looks.
 */
export function Sticky({
  top,
  bottom,
  shadow,
  variant = 'plain',
  onStuckChange,
  as: Tag = 'div',
  className,
  style,
  children,
  ...rest
}: StickyProps) {
  const edge = bottom !== undefined && top === undefined ? 'bottom' : 'top';
  const [sentinel, stuck] = useStuck<HTMLSpanElement>(edge, onStuckChange);
  const offset = length((edge === 'top' ? top : bottom) ?? 0);
  return (
    <Tag
      {...rest}
      data-edge={edge}
      data-stuck={stuck || undefined}
      data-shadow={shadow === true ? 'line' : shadow || undefined}
      data-variant={variant}
      className={cx(styles.root, className)}
      style={{ '--_offset': offset, ...style } as CSSProperties}
    >
      {children}
      <StickySentinel ref={sentinel} edge={edge} />
    </Tag>
  );
}
