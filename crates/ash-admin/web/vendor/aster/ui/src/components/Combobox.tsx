import { ChevronsUpDown } from 'lucide-react';
import {
  type ChangeEvent,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  type Ref,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import styles from './Combobox.module.css';
import { useField } from './Field';
import fieldStyles from './Input.module.css';
import {
  ClearButton,
  createLabelDefault,
  FieldEnd,
  groupOptions,
  isComposing,
  offersCreate,
  type OptionValue,
  optionMatches,
  type PickerOption,
  PickerAnnounce,
  PickerCreateRow,
  PickerGroup,
  PickerListbox,
  PickerOptionRow,
  PickerPopover,
  PickerStatus,
  stepIndex,
  useControllable,
  valueKey,
} from './PickerParts';
import { Spinner } from './Spinner';

export interface ComboboxProps<T extends OptionValue = string> {
  options: readonly PickerOption<T>[];
  /** The chosen value; null for none. Leave undefined to let the combobox keep it (`defaultValue`). */
  value?: T | null;
  defaultValue?: T | null;
  onChange?: (value: T | null, option: PickerOption<T> | null) => void;
  placeholder?: string;
  /** In the list when nothing matches what was typed. */
  emptyText?: ReactNode;
  /** A button that empties the field; Escape does too, when the list is closed. */
  clearable?: boolean;
  clearLabel?: string;
  /** Options are on their way: a spinner in the field, and `loadingText` while the list is empty. */
  loading?: boolean;
  loadingText?: ReactNode;
  /** What was typed, as it changes (and '' when the list closes): to fetch options as one types. */
  onQueryChange?: (query: string) => void;
  /** Set to false when `options` are already filtered (by a server, say). */
  filter?: boolean;
  /** Before the text when the chosen option has no icon of its own. */
  leading?: ReactNode;
  size?: 'sm' | 'md' | 'lg';
  /** The name of a hidden input that carries the value in a form. */
  name?: string;
  disabled?: boolean;
  invalid?: boolean;
  id?: string;
  /** The name of the field, where no `<Field>` labels it. */
  'aria-label'?: string;
  className?: string;
  ref?: Ref<HTMLInputElement>;
  /**
   * Makes the options creatable: when what was typed is no option's label, a
   * last row offers to create it, and this is called with the text (trimmed).
   * The owner adds the option to `options` and chooses it (`value`); a
   * promise keeps the row busy until it settles, then the list closes (after
   * a failure it stays, with what was typed).
   */
  onCreate?: (query: string) => void | Promise<unknown>;
  /** What the create row says (`Create "…"`). */
  createLabel?: (query: string) => ReactNode;
}

/** The create row's key among the options' keys. */
const CREATE = '*create';

/**
 * One of many, found by typing: a searchable select. Type to narrow the
 * options (case and accents do not matter), arrows to move, Enter to
 * choose, Escape to close. Options may have an icon, a second line and a
 * group. With `filter={false}`, `onQueryChange` and `loading`, the options
 * come from elsewhere as one types. With `onCreate`, what was typed may
 * become a new option.
 */
export function Combobox<T extends OptionValue = string>({
  options,
  value,
  defaultValue,
  onChange,
  placeholder,
  emptyText = 'No matches',
  clearable = false,
  clearLabel = 'Clear',
  loading = false,
  loadingText = 'Loading…',
  onQueryChange,
  filter = true,
  leading,
  size = 'md',
  name,
  disabled = false,
  invalid,
  id,
  'aria-label': ariaLabel,
  className,
  ref,
  onCreate,
  createLabel = createLabelDefault,
}: ComboboxProps<T>) {
  const field = useField();
  const bad = invalid ?? field.invalid ?? false;
  const uid = useId();
  const listId = `${uid}-list`;
  const optionId = (i: number) => `${uid}-opt-${i}`;

  const [selected, setSelected] = useControllable<T | null>(value, defaultValue ?? null);
  // The option last chosen, for its label while `options` no longer hold it
  // (options fetched as one types change under the field).
  const [picked, setPicked] = useState<PickerOption<T> | null>(null);
  const [open, setOpenState] = useState(false);
  const [query, setQuery] = useState('');
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const reveal = useRef(false); // scroll the active option into view after the next render
  // The text being created: the create row is busy until the owner's promise settles.
  const [creating, setCreating] = useState<string | null>(null);

  const selectedOption =
    selected == null
      ? null
      : (options.find((o) => o.value === selected) ?? (picked?.value === selected ? picked : null));
  const selectedText = selected == null ? '' : (selectedOption?.label ?? String(selected));

  // While the list is open the field holds what is typed (the chosen label is its placeholder).
  const searching = open && query.trim() !== '';
  const shown = filter && searching ? options.filter((o) => optionMatches(o, query)) : options;
  const groups = groupOptions(shown);
  const flat = groups.flatMap((g) => g.options);
  // a last row that creates what was typed (not while options are on their way: one may be it)
  const createText = creating ?? query.trim();
  const canCreate =
    !!onCreate && (creating !== null || (searching && !loading && offersCreate(options, query)));
  const createIndex = canCreate ? flat.length : -1;
  const count = flat.length + (canCreate ? 1 : 0);
  // (the create row stays where the keys are while it is busy; presses on it wait)
  const enabled = (i: number) => i === createIndex || !flat[i]?.disabled;
  let activeIndex =
    activeKey === null
      ? -1
      : activeKey === CREATE
        ? createIndex
        : flat.findIndex((o) => valueKey(o.value) === activeKey);
  if (activeIndex >= 0 && !enabled(activeIndex)) activeIndex = -1;
  if (activeIndex < 0 && !searching && selected != null) {
    activeIndex = flat.findIndex((o) => o.value === selected && !o.disabled);
  }
  if (activeIndex < 0) activeIndex = stepIndex(count, enabled, -1, 1);
  const active = flat[activeIndex];

  // The popover's list is mounted a frame or so after `open` turns true, so
  // on opening the active option is looked for until it is there (a few
  // frames at most) rather than once.
  useEffect(() => {
    if (!open || !reveal.current) return;
    if (activeIndex < 0) {
      reveal.current = false;
      return;
    }
    let tries = 0;
    let frame = 0;
    const look = () => {
      const option = document.getElementById(optionId(activeIndex));
      if (option) {
        reveal.current = false;
        option.scrollIntoView({ block: 'nearest' });
      } else if (tries++ < 10) frame = requestAnimationFrame(look);
    };
    look();
    return () => cancelAnimationFrame(frame);
  });

  function setOpen(next: boolean) {
    if (next === open) return;
    setOpenState(next);
    setActiveKey(null);
    if (next) {
      reveal.current = true;
      return;
    }
    if (query) {
      setQuery('');
      onQueryChange?.('');
    }
  }

  function pick(o: PickerOption<T>) {
    if (o.disabled) return;
    setSelected(o.value);
    setPicked(o);
    if (o.value !== selected) onChange?.(o.value, o);
    setOpen(false);
  }

  /** The create row: the owner makes the option (and chooses it); once that is done, the list closes. */
  function create() {
    if (!onCreate || creating !== null) return;
    const text = query.trim();
    if (!text) return;
    let job: void | Promise<unknown>;
    try {
      job = onCreate(text);
    } catch {
      return; // the owner says what went wrong; what was typed stays
    }
    if (!(job instanceof Promise)) {
      setOpen(false);
      return;
    }
    setCreating(text);
    job.then(
      () => {
        setCreating(null);
        setOpen(false);
      },
      () => setCreating(null),
    );
  }

  function clear() {
    setSelected(null);
    setPicked(null);
    if (selected != null) onChange?.(null, null);
    setOpen(false);
    inputRef.current?.focus();
  }

  function moveTo(i: number) {
    if (i >= 0 && i === createIndex) {
      reveal.current = true;
      setActiveKey(CREATE);
      return;
    }
    const o = flat[i];
    if (!o) return;
    reveal.current = true;
    setActiveKey(valueKey(o.value));
  }

  function onInput(e: ChangeEvent<HTMLInputElement>) {
    let next = e.target.value;
    // typed after the chosen label while closed: the search is what was typed
    if (!open && selectedText && next.startsWith(selectedText)) next = next.slice(selectedText.length);
    setQuery(next);
    setActiveKey(null);
    if (!open) setOpenState(true);
    onQueryChange?.(next);
  }

  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (isComposing(e)) return; // a syllable being composed (Korean, Chinese): its keys are the IME's
    switch (e.key) {
      case 'ArrowDown':
      case 'ArrowUp': {
        e.preventDefault();
        const step = e.key === 'ArrowDown' ? 1 : -1;
        if (!open) {
          setOpen(true);
          if (step < 0 && selected == null && !e.altKey) moveTo(stepIndex(count, enabled, count, -1));
          return;
        }
        if (e.altKey) {
          if (step < 0) setOpen(false);
          return;
        }
        moveTo(stepIndex(count, enabled, activeIndex < 0 ? (step > 0 ? -1 : count) : activeIndex, step));
        return;
      }
      case 'PageDown':
      case 'PageUp': {
        if (!open || count === 0) return;
        e.preventDefault();
        const step = e.key === 'PageDown' ? 1 : -1;
        let i = Math.max(0, Math.min(count - 1, activeIndex + step * 10));
        while (i >= 0 && i < count && !enabled(i)) i += step;
        if (i < 0 || i >= count) i = stepIndex(count, enabled, step > 0 ? count : -1, step > 0 ? -1 : 1);
        moveTo(i);
        return;
      }
      case 'Home':
      case 'End': {
        if (!open) return;
        e.preventDefault();
        moveTo(e.key === 'Home' ? stepIndex(count, enabled, -1, 1) : stepIndex(count, enabled, count, -1));
        return;
      }
      case 'Enter': {
        if (!open) return;
        e.preventDefault(); // chooses; does not submit the form
        if (active) pick(active);
        else if (activeIndex >= 0 && activeIndex === createIndex) create();
        return;
      }
      case 'Escape': {
        if (open) {
          e.preventDefault();
          setOpen(false);
        } else if (clearable && selected != null) {
          e.preventDefault();
          clear();
        }
        return;
      }
      case 'Tab': {
        if (open) setOpen(false);
        return;
      }
    }
  }

  // A press on the field opens or closes the list; on the text itself, it only opens it.
  function onFieldMouseDown(e: MouseEvent<HTMLDivElement>) {
    if (disabled || e.button !== 0) return;
    const onInputItself = e.target === inputRef.current;
    if (!onInputItself) e.preventDefault();
    inputRef.current?.focus();
    if (!open) setOpen(true);
    else if (!onInputItself) setOpen(false);
  }

  const lead = selectedOption?.icon ?? leading;
  const sections: ((typeof groups)[number] & { start: number })[] = [];
  let start = 0;
  for (const g of groups) {
    sections.push({ ...g, start });
    start += g.options.length;
  }

  const anchor = (
    <div
      ref={wrapRef}
      data-size={size}
      data-invalid={bad || undefined}
      data-disabled={disabled || undefined}
      data-open={open || undefined}
      className={cx(fieldStyles.wrap, styles.field, className)}
      onMouseDown={onFieldMouseDown}
    >
      {lead ? <span className={cx(fieldStyles.affix, styles.lead)}>{lead}</span> : null}
      <input
        ref={(el) => {
          inputRef.current = el;
          if (typeof ref === 'function') ref(el);
          else if (ref) ref.current = el;
        }}
        id={id ?? field.id}
        type="text"
        role="combobox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-autocomplete="list"
        aria-activedescendant={open && activeIndex >= 0 ? optionId(activeIndex) : undefined}
        aria-label={ariaLabel}
        aria-describedby={field.describedBy}
        aria-invalid={bad || undefined}
        aria-required={field.required || undefined}
        autoComplete="off"
        spellCheck={false}
        disabled={disabled}
        placeholder={open ? selectedText || placeholder : placeholder}
        value={open ? query : selectedText}
        title={!open && selectedText ? selectedText : undefined}
        onChange={onInput}
        onKeyDown={onKeyDown}
        className={cx(fieldStyles.input, styles.input)}
      />
      <FieldEnd>
        {loading ? <Spinner size={14} /> : null}
        {clearable && selected != null && !disabled ? (
          <ClearButton label={clearLabel} onClear={clear} />
        ) : null}
        <ChevronsUpDown aria-hidden />
      </FieldEnd>
      {name ? (
        <input
          type="hidden"
          name={name}
          value={selected == null ? '' : String(selected)}
          disabled={disabled}
        />
      ) : null}
    </div>
  );

  return (
    <PickerPopover open={open && !disabled} onOpenChange={setOpen} anchor={anchor} anchorRef={wrapRef}>
      <PickerListbox id={listId} aria-label={ariaLabel}>
        {sections.map((g, gi) => (
          <PickerGroup key={g.heading ?? `-${gi}`} id={`${uid}-group-${gi}`} heading={g.heading}>
            {g.options.map((o, oi) => {
              const i = g.start + oi;
              return (
                <PickerOptionRow
                  key={valueKey(o.value)}
                  id={optionId(i)}
                  label={o.label}
                  title={o.label}
                  description={o.description}
                  icon={o.icon}
                  disabled={o.disabled}
                  selected={o.value === selected}
                  active={i === activeIndex}
                  onPick={() => pick(o)}
                  onHover={() => setActiveKey(valueKey(o.value))}
                />
              );
            })}
          </PickerGroup>
        ))}
        {canCreate ? (
          <PickerGroup id={`${uid}-group-create`} heading={undefined}>
            <PickerCreateRow
              id={optionId(createIndex)}
              label={createLabel(createText)}
              active={activeIndex === createIndex}
              busy={creating !== null}
              onPick={create}
              onHover={() => setActiveKey(CREATE)}
            />
          </PickerGroup>
        ) : null}
      </PickerListbox>
      {flat.length === 0 && !canCreate ? (
        <PickerStatus loading={loading}>{loading ? loadingText : emptyText}</PickerStatus>
      ) : null}
      {onCreate ? <PickerAnnounce>{canCreate ? createLabel(createText) : null}</PickerAnnounce> : null}
    </PickerPopover>
  );
}
