import { Check, X } from 'lucide-react';
import { type FormEvent, type ReactNode, useEffect, useId, useRef, useState } from 'react';

import { cx } from '../utils/cx';
import { type Tone } from '../utils/tone';
import { Button } from './Button';
import styles from './Dialog.module.css';
import { Field } from './Field';
import { IconButton } from './IconButton';
import { Input } from './Input';
import { PortalContext } from './Portal';

/**
 * initialFocus picks what a dialog focuses when it opens: an element marked
 * `data-autofocus`, else its first field, else its submit button. (React's
 * `autoFocus` runs when the content mounts, before the dialog is shown, so
 * the browser's own choice would be the close button.)
 */
function initialFocus(d: HTMLDialogElement): HTMLElement | null {
  // in this order of preference (one selector list would take whichever comes first on the page)
  return (
    d.querySelector<HTMLElement>('[data-autofocus]:not(:disabled)') ??
    d.querySelector<HTMLElement>(
      'input:not([type=hidden]):not(:disabled), textarea:not(:disabled), select:not(:disabled)',
    ) ??
    d.querySelector<HTMLElement>('button[type=submit]:not(:disabled)')
  );
}

export interface DialogProps {
  open: boolean;
  /** Asked to close: Escape, the close button, a click outside. */
  onClose: () => void;
  title: ReactNode;
  description?: ReactNode;
  /** A glyph in a round tile before the title; `tone` colours it. */
  icon?: ReactNode;
  tone?: Tone;
  size?: 'sm' | 'md' | 'lg' | 'xl';
  /** Buttons at the lower right. */
  footer?: ReactNode;
  /** At the lower left, opposite the buttons. */
  footerNote?: ReactNode;
  closeLabel?: string;
  /** Makes the dialog's content a form with this submit handler. */
  onSubmit?: (e: FormEvent<HTMLFormElement>) => void;
  className?: string;
  children?: ReactNode;
}

/**
 * A question or a task that must be dealt with before anything else. It is
 * the platform's modal dialog: the page behind is inert, focus stays inside
 * and returns where it was, Escape closes.
 */
export function Dialog({
  open,
  onClose,
  title,
  description,
  icon,
  tone = 'neutral',
  size = 'md',
  footer,
  footerNote,
  closeLabel = 'Close',
  onSubmit,
  className,
  children,
}: DialogProps) {
  const ref = useRef<HTMLDialogElement>(null);
  const [el, setEl] = useState<HTMLDialogElement | null>(null);
  const titleId = useId();
  const descId = useId();

  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    if (open && !d.open) {
      d.showModal();
      initialFocus(d)?.focus();
    } else if (!open && d.open) d.close();
  }, [open]);

  const content = (
    <>
      <header className={styles.header}>
        {icon ? (
          <span className={styles.icon} data-tone={tone} aria-hidden>
            {icon}
          </span>
        ) : null}
        <div className={styles.heading}>
          <h2 id={titleId} className={styles.title}>
            {title}
          </h2>
          {description ? (
            <p id={descId} className={styles.description}>
              {description}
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
      {children ? <div className={cx(styles.body, 'dialog-text')}>{children}</div> : <div />}
      {footer || footerNote ? (
        <footer className={styles.footer}>
          {footerNote ? <span className={styles.footerNote}>{footerNote}</span> : null}
          {footer}
        </footer>
      ) : null}
    </>
  );

  return (
    <dialog
      ref={(node) => {
        ref.current = node;
        setEl(node);
      }}
      data-size={size}
      aria-labelledby={titleId}
      aria-describedby={description ? descId : undefined}
      className={cx(styles.dialog, className)}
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
            noValidate={false}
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

export interface ConfirmDialogProps {
  open: boolean;
  onCancel: () => void;
  onConfirm: () => void | Promise<void>;
  title: ReactNode;
  children?: ReactNode;
  confirmLabel: ReactNode;
  cancelLabel: ReactNode;
  /** Something that cannot be undone: the button is red. */
  danger?: boolean;
  icon?: ReactNode;
  /** The confirm button stays off until exactly this is typed. */
  typeToConfirm?: string;
  /** The label of the field to type it in. */
  typeLabel?: ReactNode;
  /** At the lower left, opposite the buttons: e.g. that it cannot be undone. */
  note?: ReactNode;
  /** While the confirmed action runs. */
  busy?: boolean;
  /** The name of the close button in the corner; "Close" by default. */
  closeLabel?: string;
}

/** Asks before something happens. For what cannot be undone, have the name typed. */
export function ConfirmDialog({
  open,
  onCancel,
  onConfirm,
  title,
  children,
  confirmLabel,
  cancelLabel,
  danger = false,
  icon,
  typeToConfirm = '',
  typeLabel,
  note,
  busy = false,
  closeLabel,
}: ConfirmDialogProps) {
  const [typed, setTyped] = useState('');
  const [wasOpen, setWasOpen] = useState(open);
  if (open !== wasOpen) {
    // opened again: what was typed belongs to the last question (it stays
    // while the dialog fades out, so the dialog does not change as it goes)
    setWasOpen(open);
    if (open) setTyped('');
  }
  const ready = !typeToConfirm || typed.trim() === typeToConfirm;
  return (
    <Dialog
      open={open}
      onClose={onCancel}
      title={title}
      icon={icon}
      tone={danger ? 'bad' : 'neutral'}
      size="md"
      className={styles.confirm}
      closeLabel={closeLabel}
      onSubmit={() => {
        if (ready && !busy) void onConfirm();
      }}
      footerNote={note}
      footer={
        <>
          <Button name="cancel" variant="ghost" onClick={onCancel}>
            {cancelLabel}
          </Button>
          <Button
            name="confirm"
            type="submit"
            variant={danger ? 'destructive' : 'primary'}
            disabled={!ready}
            loading={busy}
            data-autofocus={!typeToConfirm || undefined}
          >
            {confirmLabel}
          </Button>
        </>
      }
    >
      {children}
      {typeToConfirm ? (
        <Field label={typeLabel ?? typeToConfirm} className={styles.typeField}>
          <Input
            name="confirm-text"
            mono
            data-autofocus
            autoComplete="off"
            autoCapitalize="off"
            spellCheck={false}
            placeholder={typeToConfirm}
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
            wrapClassName={styles.typeInput}
            data-match={typed ? ready : undefined}
            trailing={
              ready ? (
                <span className={styles.typeMatch} aria-hidden>
                  <Check />
                </span>
              ) : null
            }
          />
        </Field>
      ) : null}
    </Dialog>
  );
}
