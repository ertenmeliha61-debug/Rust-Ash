import { type RefObject, useLayoutEffect, useRef } from 'react';

/**
 * useIndicator keeps one moving mark (a segmented control's thumb, a tab's
 * underline, the chosen entry of a list) over the item that is chosen: it
 * measures that item and puts its place in custom properties on the
 * container, which the mark's CSS reads: `--ind-x` and `--ind-w` across,
 * `--ind-y` and `--ind-h` down. The first placement does not animate: the
 * container gets `data-indicator="ready"` one frame later, and the mark's
 * transition is keyed to that. With nothing chosen the container has
 * `data-indicator-empty`. Sizes that change later (fonts arriving, the
 * window) are followed.
 *
 * `active` selects the chosen item inside the container, e.g.
 * `[data-state="on"]`; `key` is anything whose change moves the mark. It
 * returns the ref to put on the container.
 */
export function useIndicator<T extends HTMLElement>(
  active: string,
  key: unknown,
  axis: 'x' | 'y' = 'x',
): RefObject<T | null> {
  const container = useRef<T>(null);
  useLayoutEffect(() => {
    const root = container.current;
    if (!root) return;
    const place = () => {
      const item = root.querySelector<HTMLElement>(active);
      if (!item) {
        root.dataset.indicatorEmpty = '';
        return;
      }
      delete root.dataset.indicatorEmpty;
      if (axis === 'x') {
        root.style.setProperty('--ind-x', `${item.offsetLeft}px`);
        root.style.setProperty('--ind-w', `${item.offsetWidth}px`);
      } else {
        root.style.setProperty('--ind-y', `${item.offsetTop}px`);
        root.style.setProperty('--ind-h', `${item.offsetHeight}px`);
      }
    };
    place();
    let frame = 0;
    if (root.dataset.indicator !== 'ready') {
      frame = requestAnimationFrame(() => {
        root.dataset.indicator = 'ready';
      });
    }
    const resized = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(place);
    resized?.observe(root);
    for (const child of Array.from(root.children)) resized?.observe(child);
    return () => {
      cancelAnimationFrame(frame);
      resized?.disconnect();
    };
  }, [active, key, axis]);
  return container;
}
