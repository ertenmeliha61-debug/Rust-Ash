import { X } from 'lucide-react';
import { type KeyboardEvent, type ReactNode, type Ref, useState } from 'react';

import { cx } from '../utils/cx';
import styles from './FilterBar.module.css';
import { SearchInput } from './Input';

export interface FilterBarProps {
  /** The search text (controlled). Without `search` and `defaultSearch` there is no search field. */
  search?: string;
  /** The search text to start with (uncontrolled). */
  defaultSearch?: string;
  onSearchChange?: (text: string) => void;
  searchPlaceholder?: string;
  /** The search field's accessible name (default: its placeholder). */
  searchLabel?: string;
  /** The search input's `name`. */
  searchName?: string;
  /** Empties the search field; Escape in it does the same. */
  clearSearchLabel?: string;
  searchRef?: Ref<HTMLInputElement>;
  /** The filters in force and the way to add one: `FilterChip`s and an `AddChip`. */
  children?: ReactNode;
  /** How many results: "1,284 users". Announced politely when it changes. */
  count?: ReactNode;
  /** Lifts every filter and empties the search; shown while `active`. */
  onClearAll?: () => void;
  clearAllLabel?: string;
  /** Whether any filter is in force (default: whether there is search text). */
  active?: boolean;
  /** A way to look at the results: a `Segmented` (table, cards). */
  view?: ReactNode;
  /** At the far end: buttons (export, create). */
  actions?: ReactNode;
  size?: 'sm' | 'md';
  /** What the bar filters, for screen readers. */
  label?: string;
  className?: string;
}

/**
 * The bar above a table: a search field, the filters in force as chips,
 * how many results there are, a way to lift them all, a view switch and
 * actions. It wraps onto more lines where it has to.
 */
export function FilterBar({
  search,
  defaultSearch,
  onSearchChange,
  searchPlaceholder = 'Search',
  searchLabel,
  searchName,
  clearSearchLabel = 'Clear search',
  searchRef,
  children,
  count,
  onClearAll,
  clearAllLabel = 'Clear all',
  active,
  view,
  actions,
  size = 'md',
  label,
  className,
}: FilterBarProps) {
  const [own, setOwn] = useState(defaultSearch ?? '');
  const hasSearch = search !== undefined || defaultSearch !== undefined || onSearchChange !== undefined;
  const text = search ?? own;
  const setText = (next: string) => {
    if (search === undefined) setOwn(next);
    onSearchChange?.(next);
  };
  const filtered = active ?? text !== '';

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Escape' && text !== '') {
      e.preventDefault();
      e.stopPropagation();
      setText('');
    }
  };

  return (
    <div role="group" aria-label={label} data-size={size} className={cx(styles.root, className)}>
      <div className={styles.filters}>
        {hasSearch ? (
          <div role="search" className={styles.search}>
            <SearchInput
              ref={searchRef}
              size={size === 'sm' ? 'sm' : 'md'}
              value={text}
              name={searchName}
              placeholder={searchPlaceholder}
              aria-label={searchLabel ?? searchPlaceholder}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={onKeyDown}
              trailing={
                text !== '' ? (
                  <button
                    type="button"
                    className={styles.clearSearch}
                    aria-label={clearSearchLabel}
                    title={clearSearchLabel}
                    onClick={() => setText('')}
                  >
                    <X />
                  </button>
                ) : undefined
              }
            />
          </div>
        ) : null}
        {children}
        {onClearAll && filtered ? (
          <button
            type="button"
            className={styles.clearAll}
            onClick={() => {
              if (text !== '') setText('');
              onClearAll();
            }}
          >
            {clearAllLabel}
          </button>
        ) : null}
      </div>
      {count !== undefined || view || actions ? (
        <div className={styles.end}>
          {count !== undefined ? (
            <span className={styles.count} aria-live="polite">
              {count}
            </span>
          ) : null}
          {view}
          {actions ? <div className={styles.actions}>{actions}</div> : null}
        </div>
      ) : null}
    </div>
  );
}
