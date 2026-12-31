import { useCallback, useSyncExternalStore } from 'react';

/** Where a picture is: still on its way, here, or not coming. */
export type ImageStatus = 'loading' | 'loaded' | 'error';

interface Entry {
  status: ImageStatus;
  listeners: Set<() => void>;
  /** The request under way: held so that it is not collected before it answers. */
  request: HTMLImageElement | null;
}

// What is known of every address asked for, shared by all who ask: twenty
// avatars of one person make one request, and a picture seen once is
// "loaded" from the first render the next time (nothing flashes).
const entries = new Map<string, Entry>();
/** How many settled addresses nobody watches are remembered. */
const KEEP = 400;

function tell(entry: Entry) {
  for (const listener of Array.from(entry.listeners)) listener();
}

function request(src: string, entry: Entry) {
  if (typeof window === 'undefined' || typeof window.Image !== 'function') return;
  const img = new window.Image();
  entry.request = img;
  const settle = (status: ImageStatus) => {
    if (entry.request !== img) return; // asked again since, or already settled
    entry.request = null;
    entry.status = status;
    tell(entry);
  };
  img.onload = () => settle('loaded');
  img.onerror = () => settle('error');
  img.src = src;
  // the browser still holds it: no need to wait for the event
  if (img.complete && img.naturalWidth > 0) settle('loaded');
}

function trim() {
  if (entries.size <= KEEP) return;
  for (const [src, entry] of entries) {
    if (entries.size <= KEEP) return;
    if (entry.listeners.size === 0 && entry.request === null) entries.delete(src);
  }
}

function entryFor(src: string): Entry {
  let entry = entries.get(src);
  if (!entry) {
    entry = { status: 'loading', listeners: new Set(), request: null };
    entries.set(src, entry);
    trim();
    request(src, entry);
  } else if (entry.status === 'error' && entry.listeners.size === 0) {
    // a failure nobody was watching is not held against the address
    entry.status = 'loading';
    request(src, entry);
  }
  return entry;
}

/** Starts loading a picture before anything shows it: the neighbours of the one in view. */
export function preloadImage(src: string): void {
  if (src) entryFor(src);
}

/** Asks again for a picture that failed; everything showing it goes back to loading. */
export function retryImage(src: string): void {
  const entry = entries.get(src);
  if (!entry || entry.status !== 'error') return;
  entry.status = 'loading';
  tell(entry);
  request(src, entry);
}

/** Forgets what is known of every address (for tests). */
export function forgetImages(): void {
  entries.clear();
}

/**
 * useImageStatus loads a picture out of sight and says how it went, so that
 * something else can show in its place until it is here, and for good when
 * it never comes (an avatar's initials, a spinner, an icon). Without an
 * address it stays `loading`. A failure is asked again the next time
 * something mounts with the address, or at once with `retryImage`.
 */
export function useImageStatus(src: string | null | undefined): ImageStatus {
  const subscribe = useCallback(
    (notify: () => void) => {
      if (!src) return () => undefined;
      const entry = entryFor(src);
      entry.listeners.add(notify);
      return () => {
        entry.listeners.delete(notify);
        if (entry.listeners.size === 0 && entry.status === 'error' && entries.get(src) === entry)
          entries.delete(src);
      };
    },
    [src],
  );
  return useSyncExternalStore(
    subscribe,
    () => (src ? (entries.get(src)?.status ?? 'loading') : 'loading'),
    () => 'loading',
  );
}
