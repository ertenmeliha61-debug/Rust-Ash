import { Check, Copy, Eye, EyeOff } from 'lucide-react';
import { useCallback, useEffect, useId, useRef, useState } from 'react';

import { cx } from '../utils/cx';
import styles from './CopyField.module.css';
import { useField } from './Field';
import { IconButton } from './IconButton';
import { Input, type InputProps } from './Input';
import { VisuallyHidden } from './Text';

export type CopyState = 'idle' | 'copied' | 'failed';

/** Where the clipboard API is not there (an insecure origin): a selected text area. */
function legacyCopy(text: string): boolean {
  if (typeof document === 'undefined' || typeof document.execCommand !== 'function') return false;
  const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const area = document.createElement('textarea');
  area.value = text;
  area.setAttribute('readonly', '');
  area.style.position = 'fixed';
  area.style.opacity = '0';
  document.body.append(area);
  area.select();
  try {
    return document.execCommand('copy');
  } catch {
    return false;
  } finally {
    area.remove();
    before?.focus();
  }
}

/**
 * useCopy copies text to the clipboard and says how that went for a
 * moment (`copied` or `failed`, then `idle` again after `ms`).
 */
export function useCopy(ms = 1600): { state: CopyState; copy: (text: string) => Promise<boolean> } {
  const [state, setState] = useState<CopyState>('idle');
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = useCallback(
    async (text: string) => {
      let ok: boolean;
      try {
        if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(text);
          ok = true;
        } else ok = legacyCopy(text);
      } catch {
        ok = legacyCopy(text);
      }
      setState(ok ? 'copied' : 'failed');
      clearTimeout(timer.current);
      timer.current = setTimeout(() => setState('idle'), ms);
      return ok;
    },
    [ms],
  );
  return { state, copy };
}

export interface CopyButtonProps {
  /** What is copied; a function is asked at the moment of the click. */
  value: string | (() => string);
  label?: string;
  /** Said (and shown as a tooltip) for a moment after copying. */
  copiedLabel?: string;
  failedLabel?: string;
  size?: 'sm' | 'md' | 'lg';
  variant?: 'ghost' | 'secondary' | 'outline';
  /** Set to false where the label is visible next to the button anyway. */
  tooltip?: boolean;
  disabled?: boolean;
  name?: string;
  onCopied?: (value: string) => void;
  className?: string;
}

/** A small button that copies a string, its icon a check for a moment after. */
export function CopyButton({
  value,
  label = 'Copy',
  copiedLabel = 'Copied',
  failedLabel = 'Could not copy',
  size = 'sm',
  variant = 'ghost',
  tooltip = true,
  disabled,
  name,
  onCopied,
  className,
}: CopyButtonProps) {
  const { state, copy } = useCopy();
  const said = state === 'copied' ? copiedLabel : state === 'failed' ? failedLabel : '';
  return (
    <>
      <IconButton
        label={said || label}
        icon={state === 'copied' ? <Check className={styles.done} /> : <Copy />}
        size={size}
        variant={variant}
        tooltip={tooltip}
        disabled={disabled}
        name={name}
        data-state={state}
        className={cx(styles.button, className)}
        onClick={() => {
          const text = typeof value === 'function' ? value() : value;
          void copy(text).then((ok) => {
            if (ok) onCopied?.(text);
          });
        }}
      />
      <VisuallyHidden role="status">{said}</VisuallyHidden>
    </>
  );
}

export interface CopyFieldProps extends Omit<
  InputProps,
  'value' | 'defaultValue' | 'onChange' | 'type' | 'readOnly' | 'trailing' | 'mono'
> {
  value: string;
  /** A secret: dots until the eye shows it. */
  masked?: boolean;
  /** While masked, the last few characters stay readable (to tell secrets apart). */
  tail?: number;
  copyLabel?: string;
  copiedLabel?: string;
  failedLabel?: string;
  showLabel?: string;
  hideLabel?: string;
  onCopied?: (value: string) => void;
}

/**
 * A value to be copied, not edited: an address, a token, a command. Read
 * only, in mono, a copy button at its end that says "Copied" for a moment.
 * `masked` keeps a secret behind dots until it is asked for.
 */
export function CopyField({
  value,
  masked = false,
  tail = 0,
  copyLabel = 'Copy',
  copiedLabel = 'Copied',
  failedLabel = 'Could not copy',
  showLabel = 'Show',
  hideLabel = 'Hide',
  onCopied,
  size = 'md',
  disabled,
  id,
  wrapClassName,
  ...rest
}: CopyFieldProps) {
  const field = useField();
  const own = useId();
  const inputId = id ?? field.id ?? own;
  const [revealed, setRevealed] = useState(false);
  const { state, copy } = useCopy();
  const hidden = masked && !revealed;
  const end = tail > 0 ? value.slice(-tail) : '';
  const shown = hidden ? '•'.repeat(Math.max(8, Math.min(24, value.length - end.length))) + end : value;
  const said = state === 'copied' ? copiedLabel : state === 'failed' ? failedLabel : '';
  return (
    <>
      <Input
        {...rest}
        id={inputId}
        size={size}
        mono
        readOnly
        disabled={disabled}
        value={shown}
        data-masked={hidden || undefined}
        wrapClassName={cx(styles.wrap, wrapClassName)}
        onFocus={(e) => {
          if (!hidden) e.currentTarget.select();
          rest.onFocus?.(e);
        }}
        trailing={
          <>
            {masked ? (
              <button
                type="button"
                name="reveal"
                className={styles.reveal}
                aria-label={revealed ? hideLabel : showLabel}
                aria-controls={inputId}
                title={revealed ? hideLabel : showLabel}
                disabled={disabled}
                onClick={() => setRevealed(!revealed)}
              >
                {revealed ? <EyeOff /> : <Eye />}
              </button>
            ) : null}
            <button
              type="button"
              name="copy"
              className={styles.copy}
              data-state={state}
              aria-label={said || copyLabel}
              disabled={disabled}
              onClick={() => {
                void copy(value).then((ok) => {
                  if (ok) onCopied?.(value);
                });
              }}
            >
              <span className={styles.copyIcon} aria-hidden>
                {state === 'copied' ? <Check className={styles.done} /> : <Copy />}
              </span>
              {/* both words take their room, so the button keeps its width */}
              <span className={styles.copyText} aria-hidden>
                <span data-on={state !== 'copied' || undefined}>{copyLabel}</span>
                <span data-on={state === 'copied' || undefined}>{copiedLabel}</span>
              </span>
            </button>
          </>
        }
      />
      <VisuallyHidden role="status">{said}</VisuallyHidden>
    </>
  );
}
