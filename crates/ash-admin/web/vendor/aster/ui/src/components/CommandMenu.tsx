import { Command } from 'cmdk';
import { Search } from 'lucide-react';
import { type ReactNode, useEffect, useRef, useState } from 'react';

import { commandRank } from '../utils/commandRank';
import { cx } from '../utils/cx';
import { EXIT_MS } from '../utils/useLingering';
import styles from './CommandMenu.module.css';
import { Kbd } from './Kbd';

export interface CommandMenuProps {
  open: boolean;
  onClose: () => void;
  /** What the menu is, for screen readers. */
  label: string;
  placeholder: string;
  query: string;
  onQueryChange: (query: string) => void;
  /** Shown when nothing matches. */
  empty: ReactNode;
  /** Under the list: how to move, what else there is. */
  footer?: ReactNode;
  escLabel?: string;
  /** Set to false when the items are already filtered (by a server, say). */
  filter?: boolean;
  children: ReactNode;
}

/**
 * Everything the application can show or do, a few keystrokes away. Type to
 * narrow, arrows to move, Enter to go.
 */
export function CommandMenu({
  open,
  onClose,
  label,
  placeholder,
  query,
  onQueryChange,
  empty,
  footer,
  escLabel = 'esc',
  filter = true,
  children,
}: CommandMenuProps) {
  const ref = useRef<HTMLDialogElement>(null);
  // The content stays while the menu fades out, and goes after: an empty
  // dialog would shrink to its shadow, a line across the page.
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);
  useEffect(() => {
    if (open || !mounted) return;
    const t = setTimeout(() => setMounted(false), EXIT_MS);
    return () => clearTimeout(t);
  }, [open, mounted]);
  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    if (open && !d.open) {
      d.showModal();
      d.querySelector<HTMLInputElement>('input')?.focus(); // the content mounted before the dialog was shown
    } else if (!open && d.open) d.close();
  }, [open]);
  return (
    <dialog
      ref={ref}
      aria-label={label}
      className={styles.dialog}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onClose={() => {
        if (open) onClose();
      }}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      {open || mounted ? (
        <Command label={label} shouldFilter={filter} filter={commandRank} loop className={styles.command}>
          <div className={styles.search}>
            <Search aria-hidden />
            <Command.Input
              value={query}
              onValueChange={onQueryChange}
              placeholder={placeholder}
              className={styles.input}
            />
            <Kbd size="lg">{escLabel}</Kbd>
          </div>
          <Command.List className={styles.list}>
            <Command.Empty className={styles.empty}>{empty}</Command.Empty>
            {children}
          </Command.List>
          {footer ? <div className={styles.footer}>{footer}</div> : null}
        </Command>
      ) : null}
    </dialog>
  );
}

export function CommandGroup({
  heading,
  aside,
  children,
}: {
  heading: ReactNode;
  aside?: ReactNode;
  children: ReactNode;
}) {
  return (
    <Command.Group
      className={styles.group}
      heading={
        <>
          <span>{heading}</span>
          {aside ? <span className={styles.groupAside}>{aside}</span> : null}
        </>
      }
    >
      {children}
    </Command.Group>
  );
}

export interface CommandItemProps {
  /** What the item is matched by, with `keywords`; unique in the menu. */
  value: string;
  keywords?: string[];
  title: ReactNode;
  /** After the title, in mono: an id, a state. In a hero item, a second line. */
  meta?: ReactNode;
  icon?: ReactNode;
  /** At the far end: a time, a shortcut. */
  trailing?: ReactNode;
  /** The large first item that answers the query itself. */
  hero?: boolean;
  disabled?: boolean;
  onSelect: () => void;
}

export function CommandItem({
  value,
  keywords,
  title,
  meta,
  icon,
  trailing,
  hero,
  disabled,
  onSelect,
}: CommandItemProps) {
  return (
    <Command.Item
      value={value}
      keywords={keywords}
      disabled={disabled}
      onSelect={onSelect}
      data-hero={hero || undefined}
      className={styles.item}
    >
      {icon ? <span className={styles.itemIcon}>{icon}</span> : null}
      <span className={styles.itemText}>
        <span className={styles.itemTitle}>{title}</span>
        {meta ? <span className={cx(styles.itemMeta, 'mono')}>{meta}</span> : null}
      </span>
      {trailing ? <span className={styles.itemTrailing}>{trailing}</span> : null}
    </Command.Item>
  );
}

/** A key and what it does, for the menu's footer. */
export function CommandHint({ keys, children }: { keys: ReactNode; children: ReactNode }) {
  return (
    <span className={styles.hint}>
      {keys}
      {children}
    </span>
  );
}

export function CommandFooterEnd({ children }: { children: ReactNode }) {
  return <span className={styles.footerEnd}>{children}</span>;
}
