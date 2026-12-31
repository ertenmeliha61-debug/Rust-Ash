import { useEffect, useState } from 'react';

export interface Size {
  width: number;
  height: number;
}

/** The content box of an element, kept current; {0, 0} until it is measured. */
export function useElementSize<T extends Element>(): [ref: (node: T | null) => void, size: Size] {
  const [node, setNode] = useState<T | null>(null);
  const [size, setSize] = useState<Size>({ width: 0, height: 0 });
  useEffect(() => {
    if (!node || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const { width, height } = entry.contentRect;
      setSize((s) => (s.width === width && s.height === height ? s : { width, height }));
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, [node]);
  return [setNode, size];
}
