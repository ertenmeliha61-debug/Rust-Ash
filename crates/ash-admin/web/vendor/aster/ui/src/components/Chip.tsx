import { Plus, X } from 'lucide-react';
import { type ButtonHTMLAttributes, type HTMLAttributes, type ReactNode } from 'react';

import { cx } from '../utils/cx';
import styles from './Chip.module.css';
import { Menu } from './Menu';

export interface FilterChipProps extends HTMLAttributes<HTMLSpanElement> {
  /** What is filtered: "Owner". */
  label: ReactNode;
  /** To what: "Dana, Kemal", "> $5k". */
  value: ReactNode;
  /** Before the value: avatars, an icon. */
  leading?: ReactNode;
  onRemove?: () => void;
  removeLabel?: string;
  /**
   * The filter's choices (menu items: `MenuCheck`, `MenuRadio`…): the label
   * and value become a button that opens them, so the filter is changed
   * where it shows, as a pill in Shopify's index pages is.
   */
  menu?: ReactNode;
  /** The edit button's accessible name (default: what it shows, "Status Failed"). */
  editLabel?: string;
}

/** A filter in force, with the way to lift it. */
export function FilterChip({
  label,
  value,
  leading,
  onRemove,
  removeLabel = 'Remove',
  menu,
  editLabel,
  className,
  ...rest
}: FilterChipProps) {
  const shown = (
    <>
      <span className={styles.key}>{label}</span>
      {leading}
      <span className={styles.value}>{value}</span>
    </>
  );
  return (
    <span {...rest} className={cx(styles.root, className)}>
      {menu ? (
        <Menu
          size="sm"
          trigger={
            <button type="button" className={styles.edit} aria-label={editLabel}>
              {shown}
            </button>
          }
        >
          {menu}
        </Menu>
      ) : (
        shown
      )}
      {onRemove ? (
        <button type="button" className={styles.remove} onClick={onRemove} aria-label={removeLabel}>
          <X />
        </button>
      ) : null}
    </span>
  );
}

/** The chip that adds a filter: a plus and a word, on the glass of what is pressed. */
export function AddChip({ children, className, ...rest }: ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button type="button" {...rest} className={cx(styles.add, className)}>
      <Plus />
      {children}
    </button>
  );
}

/** A small outlined word: how one signed in, a kind, a version. */
export function Tag({ className, ...rest }: HTMLAttributes<HTMLSpanElement>) {
  return <span {...rest} className={cx(styles.tag, 'chip', className)} />;
}
