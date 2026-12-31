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

import { useElementSize } from '../hooks/useElementSize';
import { cx } from '../utils/cx';
import { useField } from './Field';
import fieldStyles from './Input.module.css';
import styles from './MultiSelect.module.css';
import {
  createLabelDefault,
  FieldEnd,
  groupOptions,
  isComposing,
  keepFocus,
  offersCreate,
  type OptionValue,
  optionMatches,
  type PickerOption,
  PickerAnnounce,
  PickerChip,
  PickerCreateRow,
  PickerGroup,
  PickerListbox,
  PickerOptionRow,
  PickerPopover,
  PickerStatus,
  stepIndex,
  useChipFit,
  useControllable,
  valueKey,
} from './PickerParts';
import { Spinner } from './Spinner';

export interface MultiSelectProps<T extends OptionValue = string> {
  options: readonly PickerOption<T>[];
  /** The chosen values, in the order they were chosen. Leave undefined to let the field keep them. */
  value?: readonly T[];
  defaultValue?: readonly T[];
  onChange?: (values: T[], options: PickerOption<T>[]) => void;
  /** In the field while nothing is chosen. */
  placeholder?: string;
  emptyText?: ReactNode;
  loading?: boolean;
  loadingText?: ReactNode;
  /** What was typed, as it changes (and '' when the list closes). */
  onQueryChange?: (query: string) => void;
  /** Set to false when `options` are already filtered (by a server, say). */
  filter?: boolean;
  /** At most this many may be chosen; the others are then disabled. */
  max?: number;
  /** At most this many chips in the field (the rest is "+N"); by default as many as fit. */
  maxChips?: number;
  /** A "select all" row at the top of the list and a "clear" button under it. */
  actions?: boolean;
  /** Selects every option the list shows (what matches the search), up to `max`; again, deselects them. */
  selectAllLabel?: string;
  clearLabel?: string;
  /** The accessible name of a chip's remove button. */
  removeLabel?: (label: string) => string;
  leading?: ReactNode;
  size?: 'sm' | 'md' | 'lg';
  /** The name of the hidden inputs (one per value) that carry the values in a form. */
  name?: string;
  disabled?: boolean;
  invalid?: boolean;
  id?: string;
  'aria-label'?: string;
  className?: string;
  ref?: Ref<HTMLInputElement>;
  /**
   * Makes the options creatable: when what was typed is no option's label, a
   * last row offers to create it, and this is called with the text (trimmed).
   * The owner adds the option to `options` and chooses it (`value`); a
   * promise keeps the row busy until it settles, then the search is emptied
   * (after a failure it stays).
   */
  onCreate?: (query: string) => void | Promise<unknown>;
  /** What the create row says (`Create "…"`). */
  createLabel?: (query: string) => ReactNode;
}

const ALL = '*all';
const CREATE = '*create';

/**
 * Several of many: the chosen ones as chips in the field (what does not fit
 * is "+N"), the list searchable, each option with a check box. Enter
 * toggles the active option and keeps the list open; Backspace in the empty
 * field takes the last chip out. With `onCreate`, what was typed may become
 * a new option.
 */
export function MultiSelect<T extends OptionValue = string>({
  options,
  value,
  defaultValue,
  onChange,
  placeholder,
  emptyText = 'No matches',
  loading = false,
  loadingText = 'Loading…',
  onQueryChange,
  filter = true,
  max,
  maxChips,
  actions = true,
  selectAllLabel = 'Select all',
  clearLabel = 'Clear',
  removeLabel = (label) => `Remove ${label}`,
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
}: MultiSelectProps<T>) {
  const field = useField();
  const bad = invalid ?? field.invalid ?? false;
  const uid = useId();
  const listId = `${uid}-list`;
  const itemId = (i: number) => `${uid}-opt-${i}`;

  const [selected, setSelected] = useControllable<readonly T[]>(value, defaultValue ?? []);
  // Options once chosen, for their labels while `options` no longer hold them.
  const [known, setKnown] = useState<ReadonlyMap<string, PickerOption<T>>>(() => new Map());
  const [open, setOpenState] = useState(false);
  const [query, setQuery] = useState('');
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const reveal = useRef(false);
  const [sizeRef, { width }] = useElementSize<HTMLDivElement>();
  // The text being created: the create row is busy until the owner's promise settles.
  const [creating, setCreating] = useState<string | null>(null);

  const chosen = new Set(selected.map(valueKey));
  const isChosen = (o: PickerOption<T>) => chosen.has(valueKey(o.value));
  const full = max !== undefined && selected.length >= max;
  const optionOff = (o: PickerOption<T>) => !!o.disabled || (full && !isChosen(o));
  const optionOf = (v: T): PickerOption<T> =>
    options.find((o) => o.value === v) ?? known.get(valueKey(v)) ?? { value: v, label: String(v) };
  const chosenOptions = selected.map(optionOf);

  const shown = filter && query.trim() ? options.filter((o) => optionMatches(o, query)) : options;
  const groups = groupOptions(shown);
  const flat = groups.flatMap((g) => g.options);
  const selectable = flat.filter((o) => !o.disabled);
  const allChosen = selectable.length > 0 && selectable.every(isChosen);
  const someChosen = !allChosen && selectable.some(isChosen);
  const withAll = actions && flat.length > 1;
  const canSelectAll = allChosen || (selectable.length > 0 && !full);

  // a last row that creates what was typed (not while options are on their way: one may be it)
  const createText = creating ?? query.trim();
  const canCreate = !!onCreate && (creating !== null || (open && !loading && offersCreate(options, query)));

  // what the arrows move over: the "select all" row, then the options, then the create row
  const keys = [
    ...(withAll ? [ALL] : []),
    ...flat.map((o) => valueKey(o.value)),
    ...(canCreate ? [CREATE] : []),
  ];
  const offset = withAll ? 1 : 0;
  const createIndex = canCreate ? keys.length - 1 : -1;
  const enabled = (i: number) =>
    i === createIndex
      ? !full // (busy, it stays where the keys are; presses on it wait)
      : i < offset
        ? canSelectAll
        : !optionOff(flat[i - offset]!);
  let activeIndex = activeKey === null ? -1 : keys.indexOf(activeKey);
  if (activeIndex >= 0 && !enabled(activeIndex)) activeIndex = -1;
  if (activeIndex < 0) activeIndex = stepIndex(keys.length, (i) => i >= offset && enabled(i), -1, 1);

  useEffect(() => {
    if (!open || !reveal.current) return;
    reveal.current = false;
    if (activeIndex >= 0) document.getElementById(itemId(activeIndex))?.scrollIntoView({ block: 'nearest' });
  });

  // How many chips fit (without layout, hidden or in tests, all are shown).
  const chipCount = Math.min(selected.length, maxChips ?? Infinity);
  const [valuesRef, moreRef, fit] = useChipFit<HTMLDivElement, HTMLSpanElement>(
    selected.length,
    query !== '',
    `${chosenOptions.map((o) => `${valueKey(o.value)}=${o.label}`).join('\u001f')}|${chipCount}|${width}|${size}`,
  );
  const visible = Math.min(chipCount, fit);
  const hidden = chosenOptions.slice(visible);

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

  function commit(next: T[], learned: PickerOption<T>[] = []) {
    setSelected(next);
    if (learned.length) {
      setKnown((m) => {
        const copy = new Map(m);
        for (const o of learned) copy.set(valueKey(o.value), o);
        return copy;
      });
    }
    onChange?.(
      next,
      next.map((v) => learned.find((o) => o.value === v) ?? optionOf(v)),
    );
  }

  function toggle(o: PickerOption<T>) {
    if (isChosen(o)) commit(selected.filter((v) => v !== o.value));
    else if (!optionOff(o)) commit([...selected, o.value], [o]);
  }

  function toggleAll() {
    if (allChosen) {
      const off = new Set(selectable.map((o) => valueKey(o.value)));
      commit(selected.filter((v) => !off.has(valueKey(v))));
      return;
    }
    const room = max === undefined ? Infinity : max - selected.length;
    const add = selectable.filter((o) => !isChosen(o)).slice(0, Math.max(0, room));
    if (add.length) commit([...selected, ...add.map((o) => o.value)], add);
  }

  /** The create row: the owner makes the option (and chooses it); once that is done, the search is emptied. */
  function create() {
    if (!onCreate || creating !== null || full) return;
    const text = query.trim();
    if (!text) return;
    const done = () => {
      setActiveKey(null);
      setQuery('');
      onQueryChange?.('');
    };
    let job: void | Promise<unknown>;
    try {
      job = onCreate(text);
    } catch {
      return; // the owner says what went wrong; what was typed stays
    }
    if (!(job instanceof Promise)) {
      done();
      return;
    }
    setCreating(text);
    job.then(
      () => {
        setCreating(null);
        done();
      },
      () => setCreating(null),
    );
  }

  function clear() {
    if (selected.length) commit([]);
    inputRef.current?.focus();
  }

  function remove(v: T) {
    commit(selected.filter((x) => x !== v));
    inputRef.current?.focus();
  }

  function moveTo(i: number) {
    const key = keys[i];
    if (key === undefined) return;
    reveal.current = true;
    setActiveKey(key);
  }

  function choose(i: number) {
    if (i < 0 || !enabled(i)) return;
    if (i === createIndex) {
      setActiveKey(CREATE);
      create();
      return;
    }
    if (i < offset) toggleAll();
    else toggle(flat[i - offset]!);
    setActiveKey(keys[i] ?? null);
  }

  function onInput(e: ChangeEvent<HTMLInputElement>) {
    const next = e.target.value;
    setQuery(next);
    setActiveKey(null);
    if (!open) setOpenState(true);
    onQueryChange?.(next);
  }

  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (isComposing(e)) return;
    const count = keys.length;
    switch (e.key) {
      case 'ArrowDown':
      case 'ArrowUp': {
        e.preventDefault();
        const step = e.key === 'ArrowDown' ? 1 : -1;
        if (!open) {
          setOpen(true);
          return;
        }
        if (e.altKey) {
          if (step < 0) setOpen(false);
          return;
        }
        moveTo(stepIndex(count, enabled, activeIndex < 0 ? (step > 0 ? -1 : count) : activeIndex, step));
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
        e.preventDefault();
        choose(activeIndex);
        return;
      }
      case 'Backspace': {
        const last = selected[selected.length - 1];
        if (query === '' && last !== undefined) {
          e.preventDefault();
          commit(selected.slice(0, -1));
        }
        return;
      }
      case 'Escape': {
        if (open) {
          e.preventDefault();
          setOpen(false);
        }
        return;
      }
      case 'Tab': {
        if (open) setOpen(false);
        return;
      }
    }
  }

  function onFieldMouseDown(e: MouseEvent<HTMLDivElement>) {
    if (disabled || e.button !== 0) return;
    if (e.target instanceof Element && e.target.closest('button')) return;
    const onInputItself = e.target === inputRef.current;
    if (!onInputItself) e.preventDefault();
    inputRef.current?.focus();
    if (!open) setOpen(true);
    else if (!onInputItself) setOpen(false);
  }

  const sections: ((typeof groups)[number] & { start: number })[] = [];
  let start = offset;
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
      {leading ? <span className={fieldStyles.affix}>{leading}</span> : null}
      <div
        ref={(el) => {
          valuesRef.current = el;
          sizeRef(el);
        }}
        className={styles.values}
      >
        {chosenOptions.slice(0, chipCount).map((o, i) => (
          <PickerChip
            key={valueKey(o.value)}
            label={o.label}
            icon={o.icon}
            removeLabel={removeLabel(o.label)}
            onRemove={() => remove(o.value)}
            disabled={disabled}
            className={cx(styles.chip, i >= visible && styles.overflow)}
          />
        ))}
        {hidden.length ? (
          <span
            ref={moreRef}
            className={styles.more}
            title={hidden.map((o) => o.label).join(', ')}
            data-count={hidden.length}
          >
            +{hidden.length}
          </span>
        ) : null}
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
          aria-activedescendant={open && activeIndex >= 0 ? itemId(activeIndex) : undefined}
          aria-label={ariaLabel}
          aria-describedby={field.describedBy}
          aria-invalid={bad || undefined}
          aria-required={field.required || undefined}
          autoComplete="off"
          spellCheck={false}
          disabled={disabled}
          placeholder={selected.length ? undefined : placeholder}
          value={query}
          onChange={onInput}
          onKeyDown={onKeyDown}
          className={cx(fieldStyles.input, styles.input)}
        />
      </div>
      <FieldEnd>
        {loading ? <Spinner size={14} /> : null}
        <ChevronsUpDown aria-hidden />
      </FieldEnd>
      {name
        ? selected.map((v) => (
            <input key={valueKey(v)} type="hidden" name={name} value={String(v)} disabled={disabled} />
          ))
        : null}
    </div>
  );

  return (
    <PickerPopover open={open && !disabled} onOpenChange={setOpen} anchor={anchor} anchorRef={wrapRef}>
      <PickerListbox id={listId} aria-label={ariaLabel} multiple>
        {withAll ? (
          <PickerOptionRow
            id={itemId(0)}
            label={selectAllLabel}
            selected={allChosen}
            mixed={someChosen}
            active={activeIndex === 0}
            disabled={!canSelectAll}
            multiple
            onPick={() => choose(0)}
            onHover={() => setActiveKey(ALL)}
            className={styles.all}
          />
        ) : null}
        {sections.map((g, gi) => (
          <PickerGroup key={g.heading ?? `-${gi}`} id={`${uid}-group-${gi}`} heading={g.heading}>
            {g.options.map((o, oi) => {
              const i = g.start + oi;
              return (
                <PickerOptionRow
                  key={valueKey(o.value)}
                  id={itemId(i)}
                  label={o.label}
                  title={o.label}
                  description={o.description}
                  icon={o.icon}
                  disabled={optionOff(o)}
                  selected={isChosen(o)}
                  active={i === activeIndex}
                  multiple
                  onPick={() => choose(i)}
                  onHover={() => setActiveKey(valueKey(o.value))}
                />
              );
            })}
          </PickerGroup>
        ))}
        {canCreate ? (
          <PickerGroup id={`${uid}-group-create`} heading={undefined}>
            <PickerCreateRow
              id={itemId(createIndex)}
              label={createLabel(createText)}
              active={activeIndex === createIndex}
              busy={creating !== null}
              disabled={full}
              multiple
              onPick={() => choose(createIndex)}
              onHover={() => setActiveKey(CREATE)}
            />
          </PickerGroup>
        ) : null}
      </PickerListbox>
      {flat.length === 0 && !canCreate ? (
        <PickerStatus loading={loading}>{loading ? loadingText : emptyText}</PickerStatus>
      ) : null}
      {onCreate ? <PickerAnnounce>{canCreate ? createLabel(createText) : null}</PickerAnnounce> : null}
      {actions ? (
        <div className={styles.footer}>
          <span className={styles.count}>
            <span className={styles.countNum}>{selected.length}</span>
            {max !== undefined ? <span className={styles.countMax}>/{max}</span> : null}
          </span>
          <button
            type="button"
            tabIndex={-1}
            className={styles.footerButton}
            disabled={selected.length === 0}
            onMouseDown={keepFocus}
            onClick={clear}
          >
            {clearLabel}
          </button>
        </div>
      ) : null}
    </PickerPopover>
  );
}
