import { X } from 'lucide-react';
import { type FormEvent, type ReactNode, useEffect, useId, useMemo, useRef, useState } from 'react';

import { cx } from '../utils/cx';
import { type Tone } from '../utils/tone';
import { useLingering } from '../utils/useLingering';
import styles from './Drawer.module.css';
import { IconButton } from './IconButton';
import { PortalContext } from './Portal';

/**
 * What a drawer focuses when it opens: an element marked `data-autofocus`,
 * else its first field when it is in view, else its submit button. (React's
 * `autoFocus` runs before the drawer is shown, so the browser's own choice
 * would be the close button.) A field below the fold, such as the comment
 * box under a record, is not where the reader starts: focusing it would
 * scroll them past what they opened.
 */
function initialFocus(d: HTMLDialogElement): HTMLElement | null {
  const chosen = d.querySelector<HTMLElement>('[data-autofocus]:not(:disabled)');
  if (chosen) return chosen;
  const field = d.querySelector<HTMLElement>(
    'input:not([type=hidden]):not(:disabled), textarea:not(:disabled), select:not(:disabled)',
  );
  // in view of the scrolling body (above the footer), not just of the drawer
  if (field && inView(field.closest<HTMLElement>(`.${styles.body}`) ?? d, field)) return field;
  return d.querySelector<HTMLElement>('button[type=submit]:not(:disabled)');
}

/** Whether an element is inside the visible part of a box (the drawer's body) as it opens. */
function inView(d: HTMLElement, el: HTMLElement): boolean {
  const box = d.getBoundingClientRect();
  const r = el.getBoundingClientRect();
  return r.top >= box.top && r.bottom <= box.bottom;
}

export interface DrawerProps {
  open: boolean;
  /** Asked to close: Escape, the close button, a click outside. */
  onClose: () => void;
  title: ReactNode;
  description?: ReactNode;
  /** A glyph in a round tile before the title; `tone` colours it. */
  icon?: ReactNode;
  tone?: Tone;
  /** The edge it slides in from. */
  side?: 'right' | 'left';
  /** Its width: 380, 480, 640 or 880 pixels (never wider than the window). */
  size?: 'sm' | 'md' | 'lg' | 'xl';
  /** Under the header, outside the scrolling body: steps, tabs, filters. */
  toolbar?: ReactNode;
  /** Buttons at the lower right, always in view. */
  footer?: ReactNode;
  /** At the lower left, opposite the buttons. */
  footerNote?: ReactNode;
  closeLabel?: string;
  /** Makes the drawer's content a form with this submit handler. */
  onSubmit?: (e: FormEvent<HTMLFormElement>) => void;
  className?: string;
  children?: ReactNode;
}

/**
 * A side sheet: details of something on the page, or a task too long for a
 * dialog (a form in steps), next to the page it belongs to. It is modal like
 * the dialog (the page behind is inert, focus stays inside and returns,
 * Escape and a click outside close it) and keeps showing what it showed
 * while it slides out, so its owner may forget its subject at once.
 */
export function Drawer({
  open,
  onClose,
  title,
  description,
  icon,
  tone = 'neutral',
  side = 'right',
  size = 'md',
  toolbar,
  footer,
  footerNote,
  closeLabel = 'Close',
  onSubmit,
  className,
  children,
}: DrawerProps) {
  const ref = useRef<HTMLDialogElement>(null);
  const [el, setEl] = useState<HTMLDialogElement | null>(null);
  const titleId = useId();
  const descId = useId();

  // What it shows: the content while open, the last of it while it leaves.
  const live = useMemo(
    () => (open ? { title, description, icon, toolbar, footer, footerNote, children } : null),
    [open, title, description, icon, toolbar, footer, footerNote, children],
  );
  const shown = useLingering(live);

  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    if (open && !d.open) {
      d.showModal();
      initialFocus(d)?.focus();
    } else if (!open && d.open) d.close();
  }, [open]);

  const content = shown ? (
    <>
      <header className={styles.header}>
        {shown.icon ? (
          <span className={styles.icon} data-tone={tone} aria-hidden>
            {shown.icon}
          </span>
        ) : null}
        <div className={styles.heading}>
          <h2 id={titleId} className={styles.title}>
            {shown.title}
          </h2>
          {shown.description ? (
            <p id={descId} className={styles.description}>
              {shown.description}
            </p>
          ) : null}
        </div>
        <IconButton
          className={styles.close}
          label={closeLabel}
          icon={<X />}
          tooltip={false}
          onClick={onClose}
        />
      </header>
      {shown.toolbar ? <div className={styles.toolbar}>{shown.toolbar}</div> : null}
      <div className={cx(styles.body, 'drawer-body')}>{shown.children}</div>
      {shown.footer || shown.footerNote ? (
        <footer className={styles.footer}>
          {shown.footerNote ? <span className={styles.footerNote}>{shown.footerNote}</span> : null}
          {shown.footer}
        </footer>
      ) : null}
    </>
  ) : null;

  return (
    <dialog
      ref={(node) => {
        ref.current = node;
        setEl(node);
      }}
      data-side={side}
      data-size={size}
      aria-labelledby={titleId}
      aria-describedby={shown?.description ? descId : undefined}
      className={cx(styles.drawer, className)}
      onCancel={(e) => {
        e.preventDefault(); // closing is the owner's decision
        onClose();
      }}
      onClose={() => {
        if (open) onClose();
      }}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose(); // the backdrop
      }}
    >
      <PortalContext value={el}>
        {onSubmit ? (
          <form
            method="dialog"
            className={styles.form}
            onSubmit={(e) => {
              e.preventDefault();
              onSubmit(e);
            }}
          >
            {content}
          </form>
        ) : (
          content
        )}
      </PortalContext>
    </dialog>
  );
}
