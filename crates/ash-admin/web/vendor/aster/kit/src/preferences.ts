// What the user chose for this browser: the theme. (The language is kept by
// the I18nProvider.)

import { useCallback, useEffect, useSyncExternalStore } from 'react';

export type Theme = 'dark' | 'light' | 'system';
export const THEME_KEY = 'aster.theme';

const listeners = new Set<() => void>();

function read(): Theme {
  try {
    const v = localStorage.getItem(THEME_KEY);
    if (v === 'dark' || v === 'light' || v === 'system') return v;
  } catch {
    // no storage
  }
  return 'dark'; // the console is designed dark; light is a choice
}

function subscribe(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

function resolve(theme: Theme): 'dark' | 'light' {
  if (theme !== 'system') return theme;
  return window.matchMedia?.('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
}

/** applyTheme sets the theme on the document; call it before the first paint. */
export function applyTheme(theme: Theme = read()): void {
  document.documentElement.dataset.theme = resolve(theme);
}

export function useTheme(): { theme: Theme; setTheme: (t: Theme) => void } {
  const theme = useSyncExternalStore(subscribe, read, () => 'dark' as Theme);
  const setTheme = useCallback((next: Theme) => {
    try {
      localStorage.setItem(THEME_KEY, next);
    } catch {
      // no storage: lasts as long as the page
    }
    // A cross-fade from one theme to the other, where the browser has it.
    const swap = () => {
      applyTheme(next);
      for (const fn of listeners) fn();
    };
    const calm = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    if (document.startViewTransition && !calm) document.startViewTransition(swap);
    else swap();
  }, []);
  useEffect(() => {
    applyTheme(theme);
    if (theme !== 'system' || !window.matchMedia) return;
    const mq = window.matchMedia('(prefers-color-scheme: light)');
    const onChange = () => applyTheme('system');
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, [theme]);
  return { theme, setTheme };
}

// The sidebar: full, or a rail of icons. Shared by the frame (its width)
// and the sidebar (its content).

const SIDEBAR_KEY = 'aster.sidebar';
const sidebarListeners = new Set<() => void>();

function readSidebar(): boolean {
  try {
    return localStorage.getItem(SIDEBAR_KEY) === 'rail';
  } catch {
    return false;
  }
}

/**
 * applyRail puts the sidebar's mode on the document (the frame's width reads
 * it): switching it then re-renders the sidebar alone, not the page beside
 * it. Call it before the first paint.
 */
export function applyRail(rail: boolean = readSidebar()): void {
  if (rail) document.documentElement.dataset.rail = 'true';
  else delete document.documentElement.dataset.rail;
}

export function useSidebarRail(): { rail: boolean; setRail: (rail: boolean) => void } {
  const rail = useSyncExternalStore(
    (fn) => {
      sidebarListeners.add(fn);
      return () => sidebarListeners.delete(fn);
    },
    readSidebar,
    () => false,
  );
  const setRail = useCallback((next: boolean) => {
    try {
      localStorage.setItem(SIDEBAR_KEY, next ? 'rail' : 'full');
    } catch {
      // no storage: lasts as long as the page
    }
    applyRail(next);
    for (const fn of sidebarListeners) fn();
  }, []);
  return { rail, setRail };
}

/** Which entries of the navigation are open; null until the user opens or closes one. */
const NAV_KEY = 'aster.nav';

export function readNavOpen(): string[] | null {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(NAV_KEY) ?? 'null');
    return Array.isArray(v) && v.every((x) => typeof x === 'string') ? v : null;
  } catch {
    return null;
  }
}

export function writeNavOpen(ids: readonly string[]): void {
  try {
    localStorage.setItem(NAV_KEY, JSON.stringify(ids));
  } catch {
    // no storage
  }
}
