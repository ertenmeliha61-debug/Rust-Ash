import { ArrowDown, ArrowUp, ArrowUpDown, ChevronLeft, ChevronRight } from 'lucide-react';
import type { Key, ReactNode } from 'react';

import { useKitText } from '../kit/state';
import { Loading } from './common';
import './table.css';

export interface Column<T> {
  id: string;
  header: ReactNode;
  cell: (row: T) => ReactNode;
  cellTitle?: (row: T) => string | undefined;
  align?: 'left' | 'right' | 'center';
  width?: string;
  className?: string;
  numeric?: boolean;
  sortable?: boolean;
  nowrap?: boolean;
  truncate?: boolean;
}

type Sort = { column: string; direction: 'asc' | 'desc' };
interface TableProps<T> {
  label: string;
  columns: Column<T>[];
  rows: T[];
  rowKey: (row: T) => Key;
  hiddenColumns?: ReadonlySet<string>;
  rowActions?: (row: T) => ReactNode;
  rowActionsLabel?: string;
  onRowClick?: (row: T) => void;
  sort?: Sort | null;
  onSortChange?: (sort: Sort | null) => void;
  loading?: boolean;
  refreshing?: boolean;
  empty?: ReactNode;
}

/** The server sorts all matching records, including those outside the current page. */
export function DataTable<T>(props: TableProps<T>) {
  const { t } = useKitText();
  const { rows, sort, onSortChange, onRowClick, rowActions } = props;
  const columns = props.columns.filter((column) => !props.hiddenColumns?.has(column.id));
  if (props.loading) return <Loading label={t('common.loading')} />;
  if (!rows.length) return props.empty ?? null;
  return (
    <div className="table-scroll">
      <table className="records" aria-label={props.label} aria-busy={props.refreshing}>
        <thead>
          <tr>
            {columns.map((column) => {
              const direction = column.id === sort?.column ? sort.direction : undefined;
              const Arrow = direction === 'asc' ? ArrowUp : direction === 'desc' ? ArrowDown : ArrowUpDown;
              return (
                <th
                  key={column.id}
                  scope="col"
                  style={{ width: column.width, textAlign: column.align ?? (column.numeric ? 'right' : 'left') }}
                  aria-sort={direction === 'asc' ? 'ascending' : direction === 'desc' ? 'descending' : undefined}
                >
                  {column.sortable && onSortChange ? (
                    <button
                      type="button"
                      onClick={() =>
                        onSortChange(
                          direction === 'desc'
                            ? null
                            : {
                                column: column.id,
                                direction: direction === 'asc' ? 'desc' : 'asc',
                              },
                        )
                      }
                    >
                      {column.header} <Arrow size={14} aria-hidden />
                    </button>
                  ) : (
                    column.header
                  )}
                </th>
              );
            })}
            {rowActions && (
              <th scope="col" className="row-actions">
                {props.rowActionsLabel}
              </th>
            )}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr
              key={props.rowKey(row)}
              tabIndex={onRowClick ? 0 : undefined}
              onKeyDown={(event) => {
                if (event.target === event.currentTarget && event.key === 'Enter') onRowClick?.(row);
              }}
              onClick={(event) => {
                if ((event.target as Element).closest('button, a, input, select, textarea, label, [role="button"]'))
                  return;
                if (window.getSelection()?.isCollapsed !== false) onRowClick?.(row);
              }}
            >
              {columns.map((column) => (
                <td
                  key={column.id}
                  className={column.className}
                  title={column.cellTitle?.(row)}
                  style={{
                    textAlign: column.align ?? (column.numeric ? 'right' : undefined),
                    fontVariantNumeric: column.numeric ? 'tabular-nums' : undefined,
                    whiteSpace: column.nowrap ? 'nowrap' : undefined,
                  }}
                >
                  {column.truncate ? <div className="clip-cell">{column.cell(row)}</div> : column.cell(row)}
                </td>
              ))}
              {rowActions && <td className="row-actions">{rowActions(row)}</td>}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

interface PagerProps {
  page: number;
  pageCount: number;
  onPage: (page: number) => void;
  status: ReactNode;
  previousLabel: string;
  nextLabel: string;
}

/** Offset-based endpoints use zero-based pages. */
export function Pager({ page, pageCount, onPage, status, previousLabel, nextLabel }: PagerProps) {
  return (
    <div className="admin-pager">
      <button type="button" aria-label={previousLabel} disabled={page <= 0} onClick={() => onPage(page - 1)}>
        <ChevronLeft size={16} aria-hidden />
      </button>
      {status}
      <button type="button" aria-label={nextLabel} disabled={page + 1 >= pageCount} onClick={() => onPage(page + 1)}>
        <ChevronRight size={16} aria-hidden />
      </button>
    </div>
  );
}

interface PaginationProps {
  page: number;
  pageSize: number;
  pageSizes?: readonly number[];
  total: number;
  variant: 'compact' | 'full';
  label: string;
  previousLabel: string;
  nextLabel: string;
  pageLabel: (n: number) => string;
  pageSizeLabel?: string;
  rangeLabel: (from: string, to: string, total: string) => string;
  formatNumber: (n: number) => string;
  onPageChange: (page: number) => void;
  onPageSizeChange?: (size: number) => void;
}

/** The page in the address bar starts at one. Bound the number of links even for very large tables. */
export function Pagination(props: PaginationProps) {
  const { page, pageSize, total, formatNumber, onPageChange, onPageSizeChange } = props;
  const count = Math.ceil(total / pageSize);
  const start = Math.max(1, Math.min(page - 2, count - 4));
  const numbers = Array.from({ length: Math.min(5, count) }, (_, i) => start + i);
  const first = total ? Math.min((page - 1) * pageSize + 1, total) : 0;
  const last = Math.min(page * pageSize, total);
  return (
    <nav className="admin-pagination" aria-label={props.label}>
      <span aria-live="polite">{props.rangeLabel(formatNumber(first), formatNumber(last), formatNumber(total))}</span>
      {onPageSizeChange && props.pageSizes && (
        <select
          aria-label={props.pageSizeLabel}
          value={pageSize}
          onChange={(e) => onPageSizeChange(Number(e.target.value))}
        >
          {props.pageSizes.map((n) => (
            <option key={n} value={n}>
              {formatNumber(n)}
            </option>
          ))}
        </select>
      )}
      <Pager
        page={page - 1}
        pageCount={count}
        previousLabel={props.previousLabel}
        nextLabel={props.nextLabel}
        onPage={(next) => onPageChange(next + 1)}
        status={
          props.variant === 'compact'
            ? props.pageLabel(page)
            : numbers.map((n) => (
                <button
                  key={n}
                  type="button"
                  aria-current={n === page ? 'page' : undefined}
                  aria-label={props.pageLabel(n)}
                  onClick={() => onPageChange(n)}
                >
                  {formatNumber(n)}
                </button>
              ))
        }
      />
    </nav>
  );
}
