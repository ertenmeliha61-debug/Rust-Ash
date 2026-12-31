import { useEffect, useRef } from 'react';

export interface Hotkey {
  key: string;
  /** ⌘ on a Mac, Ctrl elsewhere. */
  mod?: boolean;
  shift?: boolean;
  /** Also while typing in a field (a shortcut with a modifier usually is). */
  inInputs?: boolean;
  /**
   * Gives way to the page: it answers only when nothing else bound the same
   * keys with `useHotkey` (the audit page's own '/'). The shell's shortcuts
   * that a page may want for itself are such fallbacks.
   */
  fallback?: boolean;
}

function typing(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName);
}

/** The keys a binding answers, as one string: `mod+shift+k`. */
const combo = (key: string, mod: boolean, shift: boolean) =>
  `${mod ? 'mod+' : ''}${shift ? 'shift+' : ''}${key.toLowerCase()}`;

/** How many bindings that are not fallbacks answer each combination, while they are mounted. */
const claimed = new Map<string, number>();

/**
 * Calls `handler` when the shortcut is pressed anywhere on the page, unless
 * something got the key first and called `preventDefault` (a page's own
 * shortcut from the library's `useHotkeys`, a focused widget that takes the
 * key), and, for a `fallback`, unless a page bound the same keys.
 */
export function useHotkey(hotkey: Hotkey, handler: (e: KeyboardEvent) => void): void {
  const latest = useRef(handler);
  useEffect(() => {
    latest.current = handler;
  });
  const { key, mod = false, shift = false, inInputs = mod, fallback = false } = hotkey;
  useEffect(() => {
    const keys = combo(key, mod, shift);
    if (!fallback) claimed.set(keys, (claimed.get(keys) ?? 0) + 1);
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (e.key.toLowerCase() !== key.toLowerCase()) return;
      if (mod !== (e.metaKey || e.ctrlKey) || shift !== e.shiftKey || e.altKey) return;
      if (!inInputs && typing(e.target)) return;
      if (fallback && (claimed.get(keys) ?? 0) > 0) return;
      e.preventDefault();
      latest.current(e);
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      if (fallback) return;
      const left = (claimed.get(keys) ?? 1) - 1;
      if (left > 0) claimed.set(keys, left);
      else claimed.delete(keys);
    };
  }, [key, mod, shift, inInputs, fallback]);
}

/** Whether shortcuts are written with ⌘ (Apple) or Ctrl. */
export const MOD_KEY =
  typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl';
