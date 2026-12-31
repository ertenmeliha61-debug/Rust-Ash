import { useEffect, useState } from 'react';

/** How long a closing dialog takes to fade out (its exit, --dur-2, and a little more). */
export const EXIT_MS = 260;

/**
 * useLingering keeps the last value of something that closes (a dialog's
 * subject) for as long as its exit animation runs, then lets it go. A dialog
 * whose content vanished the moment it closed would shrink while it fades
 * out. While it lingers, `value` is null and the result is not: render what
 * must not outlive the closing (a secret) differently then.
 */
export function useLingering<T>(value: T | null | undefined, ms = EXIT_MS): T | null {
  const [last, setLast] = useState<T | null>(value ?? null);
  if (value != null && value !== last) setLast(value);
  useEffect(() => {
    if (value != null || last == null) return;
    const t = setTimeout(() => setLast(null), ms);
    return () => clearTimeout(t);
  }, [value, last, ms]);
  return value ?? last;
}
