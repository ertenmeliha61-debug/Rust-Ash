import { ChevronLeft, ChevronRight, ChevronsLeft, ChevronsRight, Rows3 } from 'lucide-react';
import { type ReactNode, useSyncExternalStore } from 'react';

import { cx } from '../utils/cx';
import { useIndicator } from '../utils/useIndicator';
import { IconButton } from './IconButton';
import { Select } from './Input';
import styles from './Pagination.module.css';
import { VisuallyHidden } from './Text';

export type PageItem = number | 'start-ellipsis' | 'end-ellipsis';

/**
 * The pages to offer, zero-based, with ellipses for the runs left out: the
 * first and last `boundaries`, and `siblings` either side of `page`. Past a
 * few pages the list keeps one length wherever `page` is, so the buttons do
 * not shift under the pointer.
 */
export function pageItems(page: number, pageCount: number, siblings = 1, boundaries = 1): PageItem[] {
  const count = Math.max(0, pageCount);
  const current = Math.min(Math.max(page, 0), Math.max(count - 1, 0)) + 1; // one-based below
  const range = (from: number, to: number) =>
    Array.from({ length: Math.max(0, to - from + 1) }, (_, i) => from + i);
  const start = range(1, Math.min(boundaries, count));
  const end = range(Math.max(count - boundaries + 1, boundaries + 1), count);
  const lo = Math.max(Math.min(current - siblings, count - boundaries - siblings * 2 - 1), boundaries + 2);
  const hi = Math.min(
    Math.max(current + siblings, boundaries + siblings * 2 + 2),
    end.length > 0 ? end[0]! - 2 : count - 1,
  );
  const items: PageItem[] = [...start];
  if (lo > boundaries + 2) items.push('start-ellipsis');
  else if (boundaries + 1 < count - boundaries) items.push(boundaries + 1);
  items.push(...range(lo, hi));
  if (hi < count - boundaries - 1) items.push('end-ellipsis');
  else if (count - boundaries > boundaries) items.push(count - boundaries);
  items.push(...end);
  return items.map((i) => (typeof i === 'number' ? i - 1 : i));
}

const plain = new Intl.NumberFormat('en');

// On a phone the row offers fewer pages: no siblings beside the current one,
// and no first/last arrows where the first and last pages are numbers anyway.
const PHONE = '(max-width: 640px)';
const hasMedia = () => typeof window !== 'undefined' && typeof window.matchMedia === 'function';
function watchPhone(notify: () => void) {
  if (!hasMedia()) return () => undefined;
  const query = window.matchMedia(PHONE);
  query.addEventListener?.('change', notify);
  return () => query.removeEventListener?.('change', notify);
}
const onPhone = () => hasMedia() && window.matchMedia(PHONE).matches;

export interface PaginationProps {
  /** The page shown, zero-based. */
  page: number;
  /** How many items there are in all. */
  total: number;
  /** How many items a page holds. */
  pageSize: number;
  onPageChange: (page: number) => void;
  /** The sizes to offer; with `onPageSizeChange`, a select of them. */
  pageSizes?: readonly number[];
  /**
   * A new page size. `onPageChange` is called too, with the page that keeps
   * the first item in view.
   */
  onPageSizeChange?: (size: number) => void;
  /** What the page-size select is ("Rows per page"): its name and its tooltip; the select shows the size alone. */
  pageSizeLabel?: string;
  /** The page-size select's `name`. */
  pageSizeName?: string;
  /** Pages either side of the current one (default 1). */
  siblings?: number;
  /** Pages kept at either end (default 1). */
  boundaries?: number;
  /** Buttons to the first and the last page. */
  firstLast?: boolean;
  /** `full`: the range, page numbers, a size select; `compact`: previous, "3 / 64", next. */
  variant?: 'full' | 'compact';
  size?: 'sm' | 'md';
  disabled?: boolean;
  /** How numbers are written (default: English grouping, "1,284"). */
  formatNumber?: (n: number) => string;
  /** The range shown: "1–20 of 1,284" (given the formatted numbers). */
  rangeLabel?: (from: string, to: string, total: string) => ReactNode;
  /** The compact status: "3 / 64". */
  compactLabel?: (page: string, pageCount: string) => ReactNode;
  /** A page button's accessible name (given the one-based number): "Page 3". */
  pageLabel?: (page: number) => string;
  previousLabel?: string;
  nextLabel?: string;
  firstLabel?: string;
  lastLabel?: string;
  /** What the navigation is, for screen readers. */
  label?: string;
  className?: string;
}

/**
 * Moves through a long list a page at a time: where one is ("21–40 of
 * 1,284"), the pages around it and at either end, and how many rows a page
 * holds. `Pager` is its smaller sibling (two arrows and a status).
 */
export function Pagination({
  page,
  total,
  pageSize,
  onPageChange,
  pageSizes,
  onPageSizeChange,
  pageSizeLabel = 'Rows per page',
  pageSizeName,
  siblings = 1,
  boundaries = 1,
  firstLast = false,
  variant = 'full',
  size = 'md',
  disabled = false,
  formatNumber = (n) => plain.format(n),
  rangeLabel = (from, to, all) => (from === '0' ? `0 of ${all}` : `${from}–${to} of ${all}`),
  compactLabel = (p, n) => `${p} / ${n}`,
  pageLabel = (p) => `Page ${p}`,
  previousLabel = 'Previous page',
  nextLabel = 'Next page',
  firstLabel = 'First page',
  lastLabel = 'Last page',
  label = 'Pagination',
  className,
}: PaginationProps) {
  const per = Math.max(1, pageSize);
  const pageCount = Math.max(1, Math.ceil(Math.max(0, total) / per));
  const current = Math.min(Math.max(0, page), pageCount - 1);
  const from = total > 0 ? current * per + 1 : 0;
  const to = Math.min(total, (current + 1) * per);
  const phone = useSyncExternalStore(watchPhone, onPhone, () => false);
  const items = variant === 'full' ? pageItems(current, pageCount, phone ? 0 : siblings, boundaries) : [];
  const edges = firstLast && !(phone && variant === 'full' && boundaries > 0);
  const pages = useIndicator<HTMLDivElement>(
    '[aria-current="page"]',
    `${current} ${pageCount} ${size} ${variant} ${items.length}`,
  );
  const go = (p: number) => {
    if (!disabled && p !== current && p >= 0 && p < pageCount) onPageChange(p);
  };
  const button = size === 'sm' ? 'sm' : 'md';
  const atStart = disabled || current === 0;
  const atEnd = disabled || current >= pageCount - 1;

  const arrows = (side: 'start' | 'end') =>
    side === 'start' ? (
      <>
        {edges ? (
          <IconButton
            size={button}
            label={firstLabel}
            icon={<ChevronsLeft />}
            disabled={atStart}
            onClick={() => go(0)}
          />
        ) : null}
        <IconButton
          size={button}
          label={previousLabel}
          icon={<ChevronLeft />}
          disabled={atStart}
          onClick={() => go(current - 1)}
        />
      </>
    ) : (
      <>
        <IconButton
          size={button}
          label={nextLabel}
          icon={<ChevronRight />}
          disabled={atEnd}
          onClick={() => go(current + 1)}
        />
        {edges ? (
          <IconButton
            size={button}
            label={lastLabel}
            icon={<ChevronsRight />}
            disabled={atEnd}
            onClick={() => go(pageCount - 1)}
          />
        ) : null}
      </>
    );

  return (
    <nav
      aria-label={label}
      data-variant={variant}
      data-size={size}
      data-disabled={disabled || undefined}
      className={cx(styles.root, className)}
    >
      {variant === 'full' ? (
        <span className={styles.range} aria-live="polite">
          {rangeLabel(formatNumber(from), formatNumber(to), formatNumber(total))}
        </span>
      ) : null}
      <div className={styles.end}>
        {variant === 'full' && pageSizes && pageSizes.length > 0 && onPageSizeChange ? (
          // the size alone, after a glyph of rows: its words are its name and its tooltip
          <label className={styles.sizeField} title={pageSizeLabel}>
            <VisuallyHidden>{pageSizeLabel}</VisuallyHidden>
            <Select
              size="sm"
              leading={<Rows3 />}
              name={pageSizeName}
              disabled={disabled}
              value={String(per)}
              options={pageSizes.map((s) => ({ value: String(s), label: formatNumber(s) }))}
              wrapClassName={styles.sizeSelect}
              onChange={(e) => {
                const next = Number(e.target.value);
                onPageSizeChange(next);
                const keep = Math.floor(Math.max(0, from - 1) / next);
                if (keep !== current) onPageChange(keep);
              }}
            />
          </label>
        ) : null}
        <div ref={pages} className={styles.pages}>
          {variant === 'full' ? <span className={styles.thumb} aria-hidden /> : null}
          {arrows('start')}
          {variant === 'compact' ? (
            <span className={styles.status} aria-live="polite">
              {compactLabel(formatNumber(current + 1), formatNumber(pageCount))}
            </span>
          ) : (
            items.map((it) =>
              typeof it === 'number' ? (
                <button
                  key={it}
                  type="button"
                  className={styles.page}
                  aria-label={pageLabel(it + 1)}
                  aria-current={it === current ? 'page' : undefined}
                  disabled={disabled}
                  onClick={() => go(it)}
                >
                  {formatNumber(it + 1)}
                </button>
              ) : (
                <span key={it} className={styles.ellipsis} aria-hidden>
                  …
                </span>
              ),
            )
          )}
          {arrows('end')}
        </div>
      </div>
    </nav>
  );
}
