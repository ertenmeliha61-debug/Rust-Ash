import { ChevronLeft, ChevronRight } from 'lucide-react';
import { type ReactNode } from 'react';

import { cx } from '../utils/cx';
import { IconButton } from './IconButton';
import styles from './Pager.module.css';

export interface PagerProps {
  /** Zero-based. */
  page: number;
  pageCount: number;
  onPage: (page: number) => void;
  /** Between the buttons' and the edge: "21–40 of 1,284". */
  status?: ReactNode;
  previousLabel: string;
  nextLabel: string;
  className?: string;
}

/** Moves through a long list a page at a time. */
export function Pager({ page, pageCount, onPage, status, previousLabel, nextLabel, className }: PagerProps) {
  return (
    <nav className={cx(styles.root, className)} aria-label={typeof status === 'string' ? status : undefined}>
      {status ? <span className={styles.status}>{status}</span> : null}
      <span className={styles.buttons}>
        <IconButton
          variant="secondary"
          size="sm"
          label={previousLabel}
          icon={<ChevronLeft />}
          disabled={page <= 0}
          onClick={() => onPage(page - 1)}
        />
        <IconButton
          variant="secondary"
          size="sm"
          label={nextLabel}
          icon={<ChevronRight />}
          disabled={page >= pageCount - 1}
          onClick={() => onPage(page + 1)}
        />
      </span>
    </nav>
  );
}
