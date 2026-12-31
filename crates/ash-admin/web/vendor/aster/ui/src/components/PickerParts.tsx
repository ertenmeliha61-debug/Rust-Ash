// Parts the pickers share (Combobox, MultiSelect, TagInput, DatePicker,
// DateRangePicker): the floating layer under a field, the rows of an option
// list, the chips of chosen values, and a little logic. Not exported from
// the library on their own: the pickers are the public parts.

import { AlertCircle, Check, Minus, Plus, X } from 'lucide-react';
import { Popover } from 'radix-ui';
import {
  type KeyboardEvent,
  type MouseEvent,
  type ReactElement,
  type ReactNode,
  type Ref,
  type RefObject,
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import styles from './PickerParts.module.css';
import { usePortalContainer } from './Portal';
import { Spinner } from './Spinner';
import { VisuallyHidden } from './Text';

/** What an option's value may be. */
export type OptionValue = string | number;

/** One option of a Combobox or a MultiSelect. */
export interface PickerOption<T extends OptionValue = string> {
  value: T;
  /** What the option is called: shown, searched, and put in the field once chosen. */
  label: string;
  /** A second line under the label (an email, a region code); searched too when it is text. */
  description?: ReactNode;
  /** Before the label: an avatar, a flag, an icon. */
  icon?: ReactNode;
  /** The heading the option is listed under; options of a group are listed together. */
  group?: string;
  disabled?: boolean;
  /** More words the option is found by. */
  keywords?: readonly string[];
}

// Latin letters that are not a base letter and an accent, read as the letters they stand for.
const FOLD: Record<string, string> = {
  ı: 'i',
  ł: 'l',
  ø: 'o',
  đ: 'd',
  ð: 'd',
  þ: 'th',
  ß: 'ss',
  æ: 'ae',
  œ: 'oe',
};

/** Text as search compares it: lower case, without accents ("Zoë" is "zoe", "Aydın" is "aydin"). */
export function normalizeText(text: string): string {
  return text
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase()
    .replace(/[ıłøđðþßæœ]/g, (c) => FOLD[c] ?? c);
}

/** Whether every word of the query is found in the option's label, description or keywords. */
export function optionMatches(option: PickerOption<OptionValue>, query: string): boolean {
  const words = normalizeText(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const haystack = normalizeText(
    [
      option.label,
      typeof option.description === 'string' ? option.description : '',
      ...(option.keywords ?? []),
    ].join(' '),
  );
  return words.every((w) => haystack.includes(w));
}

export interface OptionGroup<T extends OptionValue> {
  heading: string | undefined;
  options: PickerOption<T>[];
}

/** The options in groups, each group where its first option was; options without a group keep their place. */
export function groupOptions<T extends OptionValue>(options: readonly PickerOption<T>[]): OptionGroup<T>[] {
  const groups: OptionGroup<T>[] = [];
  const byHeading = new Map<string, OptionGroup<T>>();
  for (const o of options) {
    if (o.group === undefined) {
      const last = groups[groups.length - 1];
      if (last && last.heading === undefined) last.options.push(o);
      else groups.push({ heading: undefined, options: [o] });
      continue;
    }
    let g = byHeading.get(o.group);
    if (!g) {
      g = { heading: o.group, options: [] };
      byHeading.set(o.group, g);
      groups.push(g);
    }
    g.options.push(o);
  }
  return groups;
}

/** A key for a value, unique among strings and numbers. */
export function valueKey(value: OptionValue): string {
  return `${typeof value === 'number' ? 'n' : 's'}:${value}`;
}

/**
 * The index of the next enabled item from `from`, `step` at a time, going
 * round at the ends; `from` -1 with step 1 finds the first, `count` with
 * step -1 the last. -1 when no item is enabled.
 */
export function stepIndex(
  count: number,
  enabled: (i: number) => boolean,
  from: number,
  step: 1 | -1,
): number {
  for (let n = 1; n <= count; n++) {
    const i = (((from + step * n) % count) + count) % count;
    if (enabled(i)) return i;
  }
  return -1;
}

/**
 * State that the owner may hold (`value` given) or leave to the component
 * (`value` undefined, starting from `defaultValue`). The setter changes the
 * component's own copy only; the caller tells the owner.
 */
export function useControllable<T>(value: T | undefined, defaultValue: T): [T, (next: T) => void] {
  const [own, setOwn] = useState<T>(defaultValue);
  const controlled = value !== undefined;
  const set = useCallback(
    (next: T) => {
      if (!controlled) setOwn(next);
    },
    [controlled],
  );
  return [controlled ? value : own, set];
}

/**
 * Whether a key belongs to an input method composing a syllable (Korean,
 * Chinese, Japanese): those keys, Enter included, are the IME's. Safari
 * reports the Enter that ends a composition with keyCode 229 only.
 */
export function isComposing(e: KeyboardEvent): boolean {
  return e.nativeEvent.isComposing || e.keyCode === 229;
}

/** Keeps the focus where it is when the pointer goes down on something that should not take it. */
export function keepFocus(e: MouseEvent) {
  e.preventDefault();
}

export interface PickerPopoverProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The field the layer hangs from; it must take a ref. */
  anchor: ReactElement;
  /** The same field: pointer and focus inside it do not close the layer. */
  anchorRef: RefObject<HTMLElement | null>;
  /** `list` hangs at the field's width; `panel` takes the width of what it holds. */
  kind?: 'list' | 'panel';
  role?: string;
  id?: string;
  'aria-label'?: string;
  /** Where the focus goes when the layer opens (by default it stays where it is). */
  onOpenAutoFocus?: (e: Event) => void;
  /** Where the focus goes when the layer closes (by default it stays where it is). */
  onCloseAutoFocus?: (e: Event) => void;
  align?: 'start' | 'center' | 'end';
  className?: string;
  contentRef?: Ref<HTMLDivElement>;
  children: ReactNode;
}

/** Puts a node in a ref of either kind. */
function assign<T>(ref: Ref<T> | undefined, node: T | null) {
  if (typeof ref === 'function') ref(node);
  else if (ref) ref.current = node;
}

/**
 * Lifts a layer that floats from inside a modal dialog into the browser's
 * top layer. The dialog clips what it holds (a calendar under a field near
 * its edge was cut off); lifted, the layer reaches past the dialog's edges
 * and is placed, flipped and shifted by the window. It stays inside the
 * dialog's tree, so it is not inert. Without popovers it stays as it was.
 */
function liftFromDialog(content: HTMLElement | null, container: HTMLElement | undefined) {
  const wrapper = content?.parentElement;
  if (!(container instanceof HTMLDialogElement) || !wrapper) return;
  if (!wrapper.hasAttribute('data-radix-popper-content-wrapper') || typeof wrapper.showPopover !== 'function')
    return;
  try {
    if (!wrapper.hasAttribute('popover')) {
      wrapper.setAttribute('popover', 'manual');
      if (styles.lifted) wrapper.classList.add(styles.lifted);
    }
    if (!wrapper.matches(':popover-open')) wrapper.showPopover();
  } catch {
    // not on the page yet: it stays in the dialog
  }
}

/**
 * The floating layer under a picker's field: a Radix popover that is not
 * modal (a modal one would inject a <style> element), frosted like menus,
 * growing out of the field and shrinking back into it. Inside a modal
 * dialog it is lifted above the dialog, so the dialog's edges do not cut it.
 */
export function PickerPopover({
  open,
  onOpenChange,
  anchor,
  anchorRef,
  kind = 'list',
  role = 'presentation',
  id,
  'aria-label': ariaLabel,
  onOpenAutoFocus = (e) => e.preventDefault(),
  onCloseAutoFocus = (e) => e.preventDefault(),
  align = 'start',
  className,
  contentRef,
  children,
}: PickerPopoverProps) {
  const container = usePortalContainer();
  const setContent = useCallback(
    (node: HTMLDivElement | null) => {
      assign(contentRef, node);
      liftFromDialog(node, container);
    },
    [contentRef, container],
  );
  return (
    <Popover.Root open={open} onOpenChange={onOpenChange} modal={false}>
      <Popover.Anchor asChild>{anchor}</Popover.Anchor>
      <Popover.Portal container={container}>
        <Popover.Content
          ref={setContent}
          role={role}
          id={id}
          aria-label={ariaLabel}
          data-kind={kind}
          className={cx(styles.popover, className)}
          side="bottom"
          align={align}
          sideOffset={6}
          collisionPadding={8}
          onOpenAutoFocus={onOpenAutoFocus}
          onCloseAutoFocus={onCloseAutoFocus}
          onInteractOutside={(e) => {
            if (e.target instanceof Node && anchorRef.current?.contains(e.target)) e.preventDefault();
          }}
        >
          {children}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

export interface PickerListboxProps {
  id: string;
  'aria-label'?: string;
  multiple?: boolean;
  children: ReactNode;
}

/** The list of options; the focus stays in the field, which points at the active option. */
export function PickerListbox({ id, 'aria-label': ariaLabel, multiple, children }: PickerListboxProps) {
  return (
    <div
      id={id}
      role="listbox"
      aria-label={ariaLabel}
      aria-multiselectable={multiple || undefined}
      className={styles.listbox}
      onMouseDown={keepFocus}
    >
      {children}
    </div>
  );
}

/** Options under a heading. */
export function PickerGroup({
  id,
  heading,
  children,
}: {
  id: string;
  heading: string | undefined;
  children: ReactNode;
}) {
  if (heading === undefined) {
    return (
      <div role="group" className={styles.group}>
        {children}
      </div>
    );
  }
  return (
    <div role="group" aria-labelledby={id} className={styles.group}>
      <div id={id} role="presentation" className={styles.heading}>
        {heading}
      </div>
      {children}
    </div>
  );
}

export interface PickerOptionRowProps {
  id: string;
  label: ReactNode;
  /** The label's text, for its title when it is cut short. */
  title?: string;
  description?: ReactNode;
  icon?: ReactNode;
  selected: boolean;
  /** Some, not all, of what it stands for is selected (a "select all" row). */
  mixed?: boolean;
  active: boolean;
  disabled?: boolean;
  /** A box before the label (many may be chosen) or a check after it (one may be). */
  multiple?: boolean;
  onPick: () => void;
  onHover: () => void;
  className?: string;
}

/** One option: what it is, and whether it is chosen, with a check that says so. */
export function PickerOptionRow({
  id,
  label,
  title,
  description,
  icon,
  selected,
  mixed,
  active,
  disabled,
  multiple,
  onPick,
  onHover,
  className,
}: PickerOptionRowProps) {
  return (
    <div
      id={id}
      role="option"
      aria-selected={selected}
      aria-disabled={disabled || undefined}
      data-active={active || undefined}
      data-multiple={multiple || undefined}
      className={cx(styles.option, className)}
      onPointerMove={() => {
        if (!active) onHover();
      }}
      onClick={() => {
        if (!disabled) onPick();
      }}
    >
      {multiple ? (
        <span
          className={styles.box}
          data-checked={selected || undefined}
          data-mixed={mixed || undefined}
          aria-hidden
        >
          {mixed ? <Minus /> : selected ? <Check /> : null}
        </span>
      ) : null}
      {icon ? (
        <span className={styles.optionIcon} aria-hidden>
          {icon}
        </span>
      ) : null}
      <span className={styles.optionText}>
        <span className={styles.optionLabel} title={title}>
          {label}
        </span>
        {description ? <span className={styles.optionDescription}>{description}</span> : null}
      </span>
      {multiple ? null : (
        <span className={styles.check} aria-hidden>
          {selected ? <Check /> : null}
        </span>
      )}
    </div>
  );
}

/** A line in the list's place: nothing found, or still loading. */
export function PickerStatus({ loading, children }: { loading?: boolean; children: ReactNode }) {
  return (
    <div role="status" className={styles.status}>
      {loading ? <Spinner size={14} /> : null}
      {children}
    </div>
  );
}

/** The default words of a create row: `Create "…"`, what was typed set off. */
export function createLabelDefault(query: string): ReactNode {
  return (
    <>
      Create "<span className={styles.createQuery}>{query}</span>"
    </>
  );
}

/**
 * Whether a list that may grow offers to create what was typed: something
 * was typed, and no option is called that already (case and accents aside).
 */
export function offersCreate(options: readonly PickerOption<OptionValue>[], query: string): boolean {
  const q = normalizeText(query.trim());
  return q !== '' && !options.some((o) => normalizeText(o.label) === q);
}

export interface PickerCreateRowProps {
  id: string;
  /** What the row says: `Create "growth-eu"`. */
  label: ReactNode;
  active: boolean;
  /** The option is being made: a spinner, and presses wait. */
  busy?: boolean;
  disabled?: boolean;
  /** In a list of check boxes: the glyph stands where the boxes are. */
  multiple?: boolean;
  onPick: () => void;
  onHover: () => void;
}

/**
 * The last row of a list that may grow: makes an option of what was typed.
 * An option like the others to the keys and to screen readers; a plus in the
 * accent where the others have their icon or box, a spinner while it works.
 */
export function PickerCreateRow({
  id,
  label,
  active,
  busy = false,
  disabled = false,
  multiple,
  onPick,
  onHover,
}: PickerCreateRowProps) {
  return (
    <div
      id={id}
      role="option"
      aria-selected={false}
      aria-disabled={disabled || undefined}
      aria-busy={busy || undefined}
      data-active={active || undefined}
      data-multiple={multiple || undefined}
      data-busy={busy || undefined}
      data-create=""
      className={cx(styles.option, styles.create)}
      onPointerMove={() => {
        if (!active) onHover();
      }}
      onClick={() => {
        if (!disabled && !busy) onPick();
      }}
    >
      <span className={styles.createIcon} aria-hidden>
        {busy ? <Spinner size={14} /> : <Plus />}
      </span>
      <span className={styles.optionText}>
        <span className={styles.optionLabel}>{label}</span>
      </span>
    </div>
  );
}

/** Words said to screen readers as they change (a create row that appeared), unseen. */
export function PickerAnnounce({ children }: { children: ReactNode }) {
  return (
    <VisuallyHidden role="status" aria-live="polite">
      {children}
    </VisuallyHidden>
  );
}

export interface PickerChipProps {
  /** The chip's text. */
  label: string;
  icon?: ReactNode;
  /** Marked as wrong (a tag that does not pass validation): a glyph and a tint, the reason in `title`. */
  invalid?: boolean;
  title?: string;
  /** Said by screen readers after the label (why the chip is invalid). */
  note?: string;
  /** The accessible name of the remove button. */
  removeLabel: string;
  onRemove?: () => void;
  /** Whether the remove button is a stop of its own in the tab order. */
  removeTabbable?: boolean;
  /** Changes to replay a short flash (a duplicate was refused). */
  flash?: number;
  disabled?: boolean;
  /** For identifiers (`env:prod`): the label in mono. */
  mono?: boolean;
  className?: string;
}

/** A chosen value inside a field, with the way to take it out. */
export function PickerChip({
  label,
  icon,
  invalid,
  title,
  note,
  removeLabel,
  onRemove,
  removeTabbable = false,
  flash,
  disabled,
  mono,
  className,
}: PickerChipProps) {
  return (
    <span
      data-chip=""
      data-mono={mono || undefined}
      data-invalid={invalid || undefined}
      data-flash={flash ? (flash % 2 ? 'a' : 'b') : undefined}
      title={title ?? label}
      className={cx(styles.chip, className)}
    >
      {invalid ? <AlertCircle className={styles.chipGlyph} aria-hidden /> : null}
      {icon && !invalid ? (
        <span className={styles.chipIcon} aria-hidden>
          {icon}
        </span>
      ) : null}
      <span className={styles.chipLabel}>{label}</span>
      {note ? <VisuallyHidden>{note}</VisuallyHidden> : null}
      {onRemove && !disabled ? (
        <button
          type="button"
          className={styles.chipRemove}
          aria-label={removeLabel}
          tabIndex={removeTabbable ? 0 : -1}
          onMouseDown={removeTabbable ? undefined : keepFocus}
          onClick={(e) => {
            e.stopPropagation();
            onRemove();
          }}
        >
          <X />
        </button>
      ) : null}
    </span>
  );
}

/**
 * How many chips fit on a picker's one-line row beside the text: every chip
 * is laid out (those that do not fit unseen, out of the flow), measured, and
 * as many as leave room for the text and the "+N" are shown, at least one
 * (cut short when it is too long by itself). Infinity when all fit, or
 * without layout (hidden, or in tests). `layout` changes whenever
 * what is laid out does (the chips' labels, the field's width and size).
 */
export function useChipFit<R extends HTMLElement, M extends HTMLElement>(
  total: number,
  typing: boolean,
  layout: string,
): [row: RefObject<R | null>, more: RefObject<M | null>, fit: number] {
  const row = useRef<R | null>(null);
  const more = useRef<M | null>(null);
  const [fit, setFit] = useState(Infinity);
  useLayoutEffect(() => {
    const el = row.current;
    if (el) setFit(chipsThatFit(el, more.current, total, typing));
  }, [total, typing, layout]);
  return [row, more, fit];
}

/** How many of a row's chips fit beside the text and the "+N"; Infinity when all do, or nothing is laid out. */
function chipsThatFit(row: HTMLElement, more: HTMLElement | null, total: number, typing: boolean): number {
  const pad = parseFloat(getComputedStyle(row).paddingLeft) || 0;
  const room = row.clientWidth - pad - (typing ? 96 : 48);
  const chips = Array.from(row.children).filter((c): c is HTMLElement => c.hasAttribute('data-chip'));
  if (row.clientWidth === 0 || chips.length === 0) return Infinity;
  const gap = parseFloat(getComputedStyle(row).columnGap) || 0;
  const plus = more?.offsetWidth || 32;
  let used = 0;
  let n = 0;
  for (let i = 0; i < chips.length; i++) {
    const chip = chips[i];
    const w = (chip ? chipWidth(chip) : 0) + gap;
    const tail = i < total - 1 ? plus + gap : 0;
    if (used + w + tail > room) break;
    used += w;
    n = i + 1;
  }
  // the first chip stays, however long: it is cut short rather than leave a lone "+N"
  return Math.max(n, 1) >= total ? Infinity : Math.max(n, 1);
}

/** A chip's own width: the first one may already be squeezed on the row (it alone can shrink), so what its label hides is added back, up to the chip's widest. */
function chipWidth(chip: HTMLElement): number {
  const label = chip.querySelector<HTMLElement>(`.${styles.chipLabel}`);
  const hidden = label ? Math.max(0, label.scrollWidth - label.clientWidth) : 0;
  const widest = parseFloat(getComputedStyle(chip).maxWidth) || Infinity;
  return Math.min(chip.offsetWidth + hidden, Math.max(widest, chip.offsetWidth));
}

/** The small round button in a field that empties it. */
export function ClearButton({ label, onClear }: { label: string; onClear: () => void }) {
  return (
    <button
      type="button"
      tabIndex={-1}
      aria-label={label}
      title={label}
      className={styles.fieldButton}
      onMouseDown={keepFocus}
      onClick={(e) => {
        e.stopPropagation();
        onClear();
      }}
    >
      <X />
    </button>
  );
}

/** The end of a picker's field: a spinner, a clear button, a chevron. */
export function FieldEnd({ children }: { children: ReactNode }) {
  return <span className={styles.fieldEnd}>{children}</span>;
}

export { styles as pickerStyles };
