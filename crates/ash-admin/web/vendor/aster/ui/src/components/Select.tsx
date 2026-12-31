import { Check, ChevronsUpDown } from 'lucide-react';
import { Popover as PopoverPrimitive } from 'radix-ui';
import {
  type ChangeEvent,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
  type SelectHTMLAttributes,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import { useField } from './Field';
import inputStyles from './Input.module.css';
import { usePortalContainer } from './Portal';
import styles from './Select.module.css';

type ControlSize = 'sm' | 'md' | 'lg';

export interface SelectOption {
  value: string;
  label: ReactNode;
  /** A second line in the list, under the label. */
  description?: ReactNode;
  /** Before the label, in the list and in the field. */
  icon?: ReactNode;
  disabled?: boolean;
}

export interface SelectProps extends Omit<SelectHTMLAttributes<HTMLSelectElement>, 'size' | 'multiple'> {
  /** Strings are both value and label. */
  options: readonly (SelectOption | string)[];
  size?: ControlSize;
  leading?: ReactNode;
  invalid?: boolean;
  /**
   * `field` (default): a form's field. `control`: a choice among buttons (a
   * toolbar, a sidebar's footer), dressed like a secondary button.
   */
  variant?: 'field' | 'control';
  /** Shown while nothing is chosen. */
  placeholder?: string;
  wrapClassName?: string;
  /** The native `<select>` that carries the value (forms, tests). */
  ref?: Ref<HTMLSelectElement>;
}

const normal = (o: SelectOption | string): SelectOption =>
  typeof o === 'string' ? { value: o, label: o } : o;
const text = (o: SelectOption) => (typeof o.label === 'string' ? o.label : o.value);

/**
 * One of many. What one sees and works with is ours: a field that opens a
 * list in the library's style, with the keys of a select (arrows, Home and
 * End, Enter or Space to choose, Escape, typing to find). Underneath, a
 * native `<select>` keeps the value: it is what forms submit, what `name`
 * finds, and what a choice changes (with a real `change` event), so
 * `onChange={(e) => e.target.value}` works as with any select.
 */
export function Select({
  options,
  size = 'md',
  leading,
  invalid,
  variant = 'field',
  placeholder,
  wrapClassName,
  className,
  disabled,
  value,
  defaultValue,
  onChange,
  name,
  required,
  form,
  autoComplete,
  ref,
  id,
  title,
  hidden,
  style,
  'aria-label': ariaLabel,
  'aria-labelledby': ariaLabelledBy,
  ...rest
}: SelectProps) {
  const field = useField();
  const bad = invalid ?? field.invalid ?? false;
  const list = useMemo(() => options.map(normal), [options]);
  const container = usePortalContainer();
  const baseId = useId();
  const triggerId = id ?? field.id ?? `${baseId}-trigger`;
  const listId = `${baseId}-list`;
  const optionId = (i: number) => `${baseId}-opt-${i}`;

  // The value: the caller's, or our own (kept in step with the native select).
  const firstEnabled = list.find((o) => !o.disabled)?.value ?? '';
  const [own, setOwn] = useState(() => String(defaultValue ?? (placeholder ? '' : firstEnabled)));
  const current = value !== undefined ? String(value) : own;
  const chosen = list.findIndex((o) => o.value === current);
  const shown = chosen >= 0 ? list[chosen] : undefined;

  const native = useRef<HTMLSelectElement | null>(null);
  const setNative = (el: HTMLSelectElement | null) => {
    native.current = el;
    if (typeof ref === 'function') ref(el);
    else if (ref) ref.current = el;
  };

  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const trigger = useRef<HTMLButtonElement>(null);
  const wrap = useRef<HTMLSpanElement>(null);

  const enabled = (i: number) => i >= 0 && i < list.length && !list[i]?.disabled;
  const step = (from: number, by: 1 | -1) => {
    for (let i = from + by; i >= 0 && i < list.length; i += by) if (enabled(i)) return i;
    return from;
  };
  const first = () => step(-1, 1);
  const last = () => step(list.length, -1);

  const show = (at: number) => {
    if (disabled) return;
    setActive(enabled(at) ? at : enabled(chosen) ? chosen : first());
    setOpen(true);
  };
  const hide = () => setOpen(false);

  /** Chooses an option: on the native select, with the change event a select sends. */
  const choose = (i: number) => {
    const o = list[i];
    hide();
    if (!o || o.disabled || o.value === current) return;
    const el = native.current;
    if (!el) return;
    el.value = o.value;
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };

  // Typing finds an option by the start of its label.
  const typed = useRef({ text: '', at: 0 });
  const find = (key: string, from: number) => {
    const now = Date.now();
    typed.current = { text: now - typed.current.at < 600 ? typed.current.text + key : key, at: now };
    const q = typed.current.text.toLocaleLowerCase();
    const order = [...list.keys()].map((k) => (from + 1 + k) % list.length);
    // a repeated letter cycles through the options that start with it
    const repeated = q.length > 1 && [...q].every((c) => c === q[0]);
    const want = repeated ? (q[0] ?? '') : q;
    return (
      order.find(
        (i) =>
          enabled(i) &&
          text(list[i] as SelectOption)
            .toLocaleLowerCase()
            .startsWith(want),
      ) ?? -1
    );
  };

  const onKeyDown = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (disabled) return;
    const printable = e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey;
    if (!open) {
      if (['ArrowDown', 'ArrowUp', 'Enter', ' '].includes(e.key)) show(chosen);
      else if (e.key === 'Home') show(first());
      else if (e.key === 'End') show(last());
      else if (printable) show(find(e.key, chosen));
      else return;
      e.preventDefault();
      return;
    }
    switch (e.key) {
      case 'ArrowDown':
        if (e.altKey) break;
        setActive(step(active, 1));
        break;
      case 'ArrowUp':
        if (e.altKey) choose(active);
        else setActive(step(active, -1));
        break;
      case 'Home':
        setActive(first());
        break;
      case 'End':
        setActive(last());
        break;
      case 'PageDown':
        setActive(Array.from({ length: 10 }).reduce<number>((i) => step(i, 1), active));
        break;
      case 'PageUp':
        setActive(Array.from({ length: 10 }).reduce<number>((i) => step(i, -1), active));
        break;
      case 'Enter':
      case ' ':
        choose(active);
        break;
      case 'Escape':
        hide();
        break;
      case 'Tab':
        choose(active);
        return; // and on to the next field
      default:
        if (!printable) return;
        {
          const at = find(e.key, active);
          if (at >= 0) setActive(at);
        }
    }
    e.preventDefault();
  };

  // The option pointed at stays in view.
  useEffect(() => {
    if (open && active >= 0) document.getElementById(optionId(active))?.scrollIntoView({ block: 'nearest' });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, active]);

  return (
    <PopoverPrimitive.Root
      open={open}
      onOpenChange={(on) => {
        if (!on) hide();
      }}
    >
      <PopoverPrimitive.Anchor asChild>
        <span
          ref={wrap}
          data-size={size}
          data-variant={variant === 'control' ? 'control' : undefined}
          data-invalid={bad || undefined}
          data-disabled={disabled || undefined}
          data-open={open || undefined}
          hidden={hidden}
          style={style}
          className={cx(inputStyles.wrap, styles.wrap, wrapClassName)}
        >
          {leading ? <span className={inputStyles.affix}>{leading}</span> : null}
          <button
            ref={trigger}
            type="button"
            id={triggerId}
            role="combobox"
            aria-haspopup="listbox"
            aria-expanded={open}
            aria-controls={open ? listId : undefined}
            aria-activedescendant={open && active >= 0 ? optionId(active) : undefined}
            aria-label={ariaLabel}
            aria-labelledby={ariaLabelledBy}
            aria-describedby={field.describedBy}
            aria-invalid={bad || undefined}
            aria-required={required || field.required || undefined}
            title={title}
            disabled={disabled}
            className={cx(inputStyles.select, styles.trigger, className)}
            onClick={() => {
              trigger.current?.focus(); // (Safari does not focus a clicked button)
              if (open) hide();
              else show(chosen);
            }}
            onKeyDown={onKeyDown}
          >
            {shown?.icon ? (
              <span className={styles.icon} aria-hidden>
                {shown.icon}
              </span>
            ) : null}
            <span className={cx(styles.value, !shown && styles.placeholder)}>
              {shown ? shown.label : placeholder}
            </span>
          </button>
          <span className={inputStyles.chevron} aria-hidden>
            <ChevronsUpDown />
          </span>
          {/* the value, for forms and for whatever finds the field by its name */}
          <select
            ref={setNative}
            tabIndex={-1}
            aria-hidden
            className={styles.native}
            name={name}
            form={form}
            autoComplete={autoComplete}
            required={required || field.required || undefined}
            disabled={disabled}
            {...(value !== undefined ? { value: current } : { defaultValue: current })}
            onChange={(e: ChangeEvent<HTMLSelectElement>) => {
              setOwn(e.target.value);
              onChange?.(e);
            }}
            {...rest}
          >
            {placeholder && !shown ? <option value="" /> : null}
            {list.map((o) => (
              <option key={o.value} value={o.value} disabled={o.disabled}>
                {text(o)}
              </option>
            ))}
          </select>
        </span>
      </PopoverPrimitive.Anchor>
      <PopoverPrimitive.Portal container={container}>
        <PopoverPrimitive.Content
          id={listId}
          role="listbox"
          aria-labelledby={field.labelId ?? triggerId}
          data-size={size}
          className={styles.list}
          side="bottom"
          align="start"
          sideOffset={6}
          collisionPadding={8}
          // the focus stays on the field, as with a select
          onOpenAutoFocus={(e) => e.preventDefault()}
          onCloseAutoFocus={(e) => e.preventDefault()}
          onInteractOutside={(e) => {
            // a click on the field itself toggles it (below), not this
            if (wrap.current?.contains(e.target as Node)) e.preventDefault();
          }}
        >
          {list.map((o, i) => (
            <div
              key={o.value}
              id={optionId(i)}
              role="option"
              aria-selected={i === chosen}
              aria-disabled={o.disabled || undefined}
              data-active={i === active || undefined}
              className={styles.option}
              onPointerMove={() => {
                if (!o.disabled && i !== active) setActive(i);
              }}
              onPointerDown={(e) => e.preventDefault()} // keep the focus on the field
              onClick={() => {
                if (!o.disabled) {
                  choose(i);
                  trigger.current?.focus();
                }
              }}
            >
              {o.icon ? (
                <span className={styles.icon} aria-hidden>
                  {o.icon}
                </span>
              ) : null}
              <span className={styles.optionText}>
                <span className={styles.optionLabel}>{o.label}</span>
                {o.description ? <span className={styles.optionDescription}>{o.description}</span> : null}
              </span>
              <Check className={styles.check} aria-hidden />
            </div>
          ))}
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </PopoverPrimitive.Root>
  );
}
