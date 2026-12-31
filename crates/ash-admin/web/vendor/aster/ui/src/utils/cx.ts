import clsx, { type ClassValue } from 'clsx';

/** Joins class names; falsy values are left out. */
export function cx(...values: ClassValue[]): string {
  return clsx(values);
}
