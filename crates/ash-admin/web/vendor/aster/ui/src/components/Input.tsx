import { Search, X } from 'lucide-react';
import {
  type ChangeEvent,
  type InputHTMLAttributes,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
  type TextareaHTMLAttributes,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import { useField } from './Field';
import styles from './Input.module.css';

type ControlSize = 'sm' | 'md' | 'lg';

export interface InputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, 'size'> {
  size?: ControlSize;
  /** Before the text: an icon. */
  leading?: ReactNode;
  /** After the text: a unit, a shortcut, a button. */
  trailing?: ReactNode;
  /** For identifiers, paths, addresses. */
  mono?: boolean;
  invalid?: boolean;
  /** The class of the box around the input. */
  wrapClassName?: string;
  ref?: Ref<HTMLInputElement>;
}

export function Input({
  size = 'md',
  leading,
  trailing,
  mono,
  invalid,
  wrapClassName,
  className,
  disabled,
  ...rest
}: InputProps) {
  const field = useField();
  const bad = invalid ?? field.invalid ?? false;
  return (
    <span
      data-size={size}
      data-invalid={bad || undefined}
      data-disabled={disabled || undefined}
      className={cx(styles.wrap, wrapClassName)}
    >
      {leading ? <span className={styles.affix}>{leading}</span> : null}
      <input
        id={field.id}
        aria-describedby={field.describedBy}
        aria-invalid={bad || undefined}
        required={field.required || undefined}
        autoComplete="off"
        spellCheck={false}
        {...rest}
        disabled={disabled}
        data-mono={mono || undefined}
        className={cx(styles.input, className)}
      />
      {trailing ? <span className={styles.affix}>{trailing}</span> : null}
    </span>
  );
}

export interface SearchInputProps extends InputProps {
  /** What the field searches, for screen readers: its accessible name ("Search requests"). */
  label?: string;
  /**
   * A button that empties the field, shown while there is text; Escape does
   * the same. The focus stays in the field either way.
   */
  clearable?: boolean;
  /** The clear button's accessible name (default "Clear search"). */
  clearLabel?: string;
  /** The field was emptied by its button or by Escape (its `onChange` has said so too). */
  onClear?: () => void;
}

/** Hands the field to the caller's ref too. */
function passRef(ref: Ref<HTMLInputElement> | undefined, el: HTMLInputElement | null) {
  if (typeof ref === 'function') ref(el);
  else if (ref) ref.current = el;
}

/** Writes a value into an input as typing would, so that its `onChange` hears of it (controlled or not). */
function typeInto(input: HTMLInputElement, value: string): void {
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
  if (set) set.call(input, value);
  else input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
}

/**
 * An input for finding things: a lens before the text, `type="search"`.
 * With `clearable`, a button empties it while it holds text, and so does
 * Escape (a dialog around it stays open then).
 */
export function SearchInput({
  label,
  clearable = false,
  clearLabel = 'Clear search',
  onClear,
  ...props
}: SearchInputProps) {
  const { value, defaultValue, onChange, onKeyDown, trailing, ref, ...rest } = props;
  const own = useRef<HTMLInputElement | null>(null);
  const [typed, setTyped] = useState(() => String(defaultValue ?? ''));
  const text = value !== undefined && value !== null ? String(value) : typed;
  const named = label ?? rest['aria-label'];
  if (!clearable) {
    return <Input type="search" leading={<Search />} {...props} aria-label={named} />;
  }

  const clear = () => {
    const input = own.current;
    if (!input) return;
    typeInto(input, '');
    input.focus();
    onClear?.();
  };
  const showClear = text !== '' && !rest.disabled && !rest.readOnly;
  return (
    <Input
      type="search"
      leading={<Search />}
      {...rest}
      aria-label={named}
      ref={(el) => {
        own.current = el;
        passRef(ref, el);
      }}
      value={value}
      defaultValue={defaultValue}
      onChange={(e) => {
        setTyped(e.target.value);
        onChange?.(e);
      }}
      onKeyDown={(e: KeyboardEvent<HTMLInputElement>) => {
        onKeyDown?.(e);
        if (e.defaultPrevented || e.key !== 'Escape' || e.currentTarget.value === '') return;
        e.preventDefault();
        e.stopPropagation(); // the text goes, not the dialog around it
        clear();
      }}
      trailing={
        showClear || trailing ? (
          <>
            {showClear ? (
              <button
                type="button"
                className={styles.clear}
                aria-label={clearLabel}
                title={clearLabel}
                // Escape does the same, and the button is gone once the text is: it takes no tab stop
                tabIndex={-1}
                onPointerDown={(e) => e.preventDefault()} // the field keeps the focus
                onClick={clear}
              >
                <X />
              </button>
            ) : null}
            {trailing}
          </>
        ) : undefined
      }
    />
  );
}

export interface TextareaProps extends TextareaHTMLAttributes<HTMLTextAreaElement> {
  mono?: boolean;
  invalid?: boolean;
  /**
   * Grows with its text, from `minRows` to `maxRows` (past which it
   * scrolls); the handle that resizes it by hand goes.
   */
  autosize?: boolean;
  /** The fewest rows shown with `autosize` (2). */
  minRows?: number;
  /** The most rows it grows to with `autosize`; without it, as many as the text has. */
  maxRows?: number;
  /**
   * The length under the field, `120 / 500` with `maxLength`: amber near
   * the limit, red past it. A function writes it its own way.
   */
  count?: boolean | ((length: number, max: number | undefined) => ReactNode);
  /**
   * With `count` and `maxLength`: more than the limit may be typed (and
   * pasted whole); the count turns red and the field invalid instead of the
   * text being cut.
   */
  allowOverflow?: boolean;
  ref?: Ref<HTMLTextAreaElement>;
}

/** The share of `maxLength` from which the count warns. */
const NEAR_LIMIT = 0.9;

/**
 * Text of several lines. With `autosize` it grows with what it holds; with
 * `count` it shows its length, against `maxLength` when there is one.
 */
export function Textarea(props: TextareaProps) {
  const field = useField();
  if (props.autosize || props.count) return <LiveTextarea {...props} />;
  const {
    mono,
    invalid,
    className,
    autosize: _autosize,
    minRows: _minRows,
    maxRows: _maxRows,
    count: _count,
    allowOverflow: _allowOverflow,
    ...rest
  } = props;
  const bad = invalid ?? field.invalid ?? false;
  return (
    <textarea
      id={field.id}
      aria-describedby={field.describedBy}
      aria-invalid={bad || undefined}
      required={field.required || undefined}
      spellCheck={false}
      {...rest}
      data-mono={mono || undefined}
      className={cx(styles.textarea, className)}
    />
  );
}

/** The textarea that measures itself (`autosize`) or counts its text (`count`). */
function LiveTextarea({
  mono,
  invalid,
  className,
  autosize = false,
  minRows = 2,
  maxRows,
  count = false,
  allowOverflow = false,
  maxLength,
  value,
  defaultValue,
  onChange,
  ref,
  ...rest
}: TextareaProps) {
  const field = useField();
  const countId = useId();
  const own = useRef<HTMLTextAreaElement | null>(null);
  const [typed, setTyped] = useState(() => String(defaultValue ?? '').length);
  const length = value !== undefined ? String(value).length : typed;
  const over = !!count && maxLength !== undefined && length > maxLength;
  const bad = (invalid ?? field.invalid ?? false) || over;

  /** Sets the height to that of the text, within the rows allowed. */
  const fit = useCallback(() => {
    const el = own.current;
    if (!el || !autosize) return;
    const computed = getComputedStyle(el);
    const line = parseFloat(computed.lineHeight) || parseFloat(computed.fontSize) * 1.5 || 21;
    const padding = (parseFloat(computed.paddingTop) || 0) + (parseFloat(computed.paddingBottom) || 0);
    const least = Math.max(1, minRows) * line + padding;
    const most = maxRows ? Math.max(maxRows, minRows) * line + padding : Infinity;
    el.style.height = 'auto'; // so that it can shrink too
    const wanted = el.scrollHeight;
    el.style.height = `${Math.min(most, Math.max(least, wanted))}px`;
    el.style.overflowY = wanted > most ? 'auto' : 'hidden';
  }, [autosize, minRows, maxRows]);

  useLayoutEffect(() => {
    fit();
  }, [fit, value]);

  // Its lines wrap elsewhere when its width changes. Where sizes cannot be
  // observed, it is measured when its text changes only.
  useEffect(() => {
    const el = own.current;
    if (!el || !autosize || typeof ResizeObserver === 'undefined') return;
    let width = el.clientWidth;
    const observer = new ResizeObserver(() => {
      if (el.clientWidth === width) return; // its own change of height
      width = el.clientWidth;
      fit();
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [autosize, fit]);

  const tone =
    maxLength === undefined
      ? undefined
      : length > maxLength
        ? 'bad'
        : length >= maxLength * NEAR_LIMIT
          ? 'warn'
          : undefined;
  const area = (
    <textarea
      id={field.id}
      aria-describedby={[field.describedBy, count ? countId : null].filter(Boolean).join(' ') || undefined}
      aria-invalid={bad || undefined}
      required={field.required || undefined}
      spellCheck={false}
      rows={autosize ? minRows : undefined}
      {...rest}
      ref={(el) => {
        own.current = el;
        if (typeof ref === 'function') ref(el);
        else if (ref) ref.current = el;
      }}
      value={value}
      defaultValue={defaultValue}
      maxLength={count && allowOverflow ? undefined : maxLength}
      onChange={(e: ChangeEvent<HTMLTextAreaElement>) => {
        setTyped(e.target.value.length);
        onChange?.(e);
        if (value === undefined) fit(); // it keeps its own text: nothing else says that it changed
      }}
      data-mono={mono || undefined}
      data-autosize={autosize || undefined}
      className={cx(styles.textarea, className)}
    />
  );
  if (!count) return area;
  return (
    <span className={styles.textareaWrap}>
      {area}
      <span id={countId} className={styles.count} data-tone={tone}>
        {typeof count === 'function'
          ? count(length, maxLength)
          : maxLength !== undefined
            ? `${length} / ${maxLength}`
            : length}
      </span>
    </span>
  );
}

export { Select, type SelectOption, type SelectProps } from './Select';
