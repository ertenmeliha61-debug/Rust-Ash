import { Clock } from 'lucide-react';
import {
  type ChangeEvent,
  type KeyboardEvent,
  type MouseEvent,
  type Ref,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import { useField } from './Field';
import fieldStyles from './Input.module.css';
import {
  ClearButton,
  FieldEnd,
  isComposing,
  keepFocus,
  PickerListbox,
  PickerOptionRow,
  PickerPopover,
  stepIndex,
  useControllable,
} from './PickerParts';
import styles from './TimePicker.module.css';

/** Why typed text was not taken: not a time (`format`), or one outside `min`..`max` (`unavailable`). */
export type TimeInputError = 'format' | 'unavailable';

/** A time of day, 24-hour. */
export interface TimeOfDay {
  hours: number;
  minutes: number;
  seconds: number;
}

const DAY = 86_400;
const pad = (n: number) => String(n).padStart(2, '0');
const secondsOf = (t: TimeOfDay) => t.hours * 3600 + t.minutes * 60 + t.seconds;
const timeAt = (s: number): TimeOfDay => ({
  hours: Math.floor(s / 3600),
  minutes: Math.floor((s % 3600) / 60),
  seconds: s % 60,
});

/** A value (`HH:mm` or `HH:mm:ss`) as a time; null for '' and for what is no time. */
function readValue(value: string | undefined): TimeOfDay | null {
  const m = /^(\d{1,2}):(\d{2})(?::(\d{2}))?$/.exec(value?.trim() ?? '');
  if (!m) return null;
  const t = { hours: Number(m[1]), minutes: Number(m[2]), seconds: Number(m[3] ?? 0) };
  return t.hours > 23 || t.minutes > 59 || t.seconds > 59 ? null : t;
}

/**
 * The time a person typed, or null when the text is not one. Digits alone
 * end in the minutes (`930` and `0930` are 09:30, `21` is 21:00, `093015`
 * has seconds); `:`, `.` or a space may part them (`9:30`, `9.30`,
 * `9:30:15`); `am` or `pm` (`a`, `p`, `a.m.`) makes it a 12-hour time
 * (`9.30pm` is 21:30, `12am` midnight). `labels` are more words for the two
 * halves of the day (`오전`, `下午`), before or after the time.
 */
export function parseTimeText(text: string, labels: { am?: string; pm?: string } = {}): TimeOfDay | null {
  let t = text.trim().toLowerCase();
  let half: 'am' | 'pm' | null = null;
  for (const [word, which] of [
    [labels.am, 'am'],
    [labels.pm, 'pm'],
  ] as const) {
    const w = word?.trim().toLowerCase();
    if (!w || half) continue;
    if (t.endsWith(w)) {
      t = t.slice(0, -w.length);
      half = which;
    } else if (t.startsWith(w)) {
      t = t.slice(w.length);
      half = which;
    }
  }
  if (!half) {
    const m = /([ap])\.?(?:m\.?)?$/.exec(t);
    if (m) {
      half = m[1] === 'a' ? 'am' : 'pm';
      t = t.slice(0, m.index);
    }
  }
  t = t.trim();
  let parts: (string | undefined)[];
  if (/^\d+$/.test(t)) {
    if (t.length <= 2) parts = [t];
    else if (t.length <= 4) parts = [t.slice(0, -2), t.slice(-2)];
    else if (t.length <= 6) parts = [t.slice(0, -4), t.slice(-4, -2), t.slice(-2)];
    else return null;
  } else {
    const m = /^(\d{1,2})\s*[:.\s]\s*(\d{2})(?:\s*[:.\s]\s*(\d{2}))?$/.exec(t);
    if (!m) return null;
    parts = [m[1], m[2], m[3]];
  }
  let hours = Number(parts[0]);
  const minutes = Number(parts[1] ?? 0);
  const seconds = Number(parts[2] ?? 0);
  if (minutes > 59 || seconds > 59) return null;
  if (half) {
    if (hours < 1 || hours > 12) return null;
    hours = (hours % 12) + (half === 'pm' ? 12 : 0);
  } else if (hours > 23) return null;
  return { hours, minutes, seconds };
}

interface Cell {
  key: string;
  label: string;
  /** The time the value becomes when the cell is chosen. */
  pick: TimeOfDay;
  selected: boolean;
  disabled: boolean;
}

interface Column {
  id: 'hours' | 'minutes' | 'seconds' | 'period';
  label: string;
  cells: Cell[];
}

interface ColumnOptions {
  withSeconds: boolean;
  hourCycle: 12 | 24;
  minuteStep: number;
  secondStep: number;
  minS: number;
  maxS: number;
  labels: Record<Column['id'], string>;
  am: string;
  pm: string;
}

/** The columns of the panel for a time (null: none chosen yet; a choice then starts from the earliest time). */
function buildColumns(time: TimeOfDay | null, o: ColumnOptions): Column[] {
  const base = time ?? timeAt(o.minS);
  const clamp = (t: TimeOfDay) => timeAt(Math.min(o.maxS, Math.max(o.minS, secondsOf(t))));
  /** Whether some time from `from` to `to` may be chosen. */
  const within = (from: number, to: number) => to >= o.minS && from <= o.maxS;
  const every = (step: number) => {
    const by = Math.max(1, Math.floor(step));
    return Array.from({ length: Math.ceil(60 / by) }, (_, i) => i * by);
  };
  const late = base.hours >= 12;
  const hours =
    o.hourCycle === 24 ? Array.from({ length: 24 }, (_, h) => h) : [12, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

  const columns: Column[] = [
    {
      id: 'hours',
      label: o.labels.hours,
      cells: hours.map((h) => {
        const h24 = o.hourCycle === 24 ? h : (h % 12) + (late ? 12 : 0);
        return {
          key: `h${h}`,
          label: o.hourCycle === 24 ? pad(h) : String(h),
          pick: clamp({ ...base, hours: h24 }),
          selected: time?.hours === h24,
          disabled: !within(h24 * 3600, h24 * 3600 + 3599),
        };
      }),
    },
    {
      id: 'minutes',
      label: o.labels.minutes,
      cells: every(o.minuteStep).map((m) => {
        const from = base.hours * 3600 + m * 60;
        return {
          key: `m${m}`,
          label: pad(m),
          pick: clamp({ ...base, minutes: m }),
          selected: time?.minutes === m,
          disabled: !within(from, o.withSeconds ? from + 59 : from),
        };
      }),
    },
  ];
  if (o.withSeconds) {
    columns.push({
      id: 'seconds',
      label: o.labels.seconds,
      cells: every(o.secondStep).map((s) => {
        const at = base.hours * 3600 + base.minutes * 60 + s;
        return {
          key: `s${s}`,
          label: pad(s),
          pick: { ...base, seconds: s },
          selected: time?.seconds === s,
          disabled: !within(at, at),
        };
      }),
    });
  }
  if (o.hourCycle === 12) {
    columns.push({
      id: 'period',
      label: o.labels.period,
      cells: [false, true].map((pm) => ({
        key: pm ? 'pm' : 'am',
        label: pm ? o.pm : o.am,
        pick: clamp({ ...base, hours: (base.hours % 12) + (pm ? 12 : 0) }),
        selected: time !== null && time.hours >= 12 === pm,
        disabled: !within(pm ? DAY / 2 : 0, pm ? DAY - 1 : DAY / 2 - 1),
      })),
    });
  }
  return columns;
}

/** The cell of a column that is in the tab order: the chosen one, else the first that can be chosen. */
function stopOf(column: Column | undefined): number {
  if (!column) return -1;
  const chosen = column.cells.findIndex((c) => c.selected && !c.disabled);
  return chosen >= 0 ? chosen : column.cells.findIndex((c) => !c.disabled);
}

export interface TimePickerProps {
  /** The time, 24-hour: `HH:mm` (`HH:mm:ss` with `withSeconds`); '' for none. Leave undefined to let the picker keep it. */
  value?: string;
  defaultValue?: string;
  onChange?: (value: string) => void;
  /** Seconds too: in the value, in the text, and as a third column. */
  withSeconds?: boolean;
  /** How a time is written, in the field and in the popover: `09:30` (24, the default) or `9:30 AM`. The value is 24-hour either way. */
  hourCycle?: 12 | 24;
  /** The word for the first half of the day, with `hourCycle={12}`. */
  amLabel?: string;
  /** The word for the second half of the day. */
  pmLabel?: string;
  /** The minutes the column offers: every that many (any minute can still be typed). */
  minuteStep?: number;
  /** The seconds the column offers: every that many. */
  secondStep?: number;
  /** A list of times in place of the columns: every `step` minutes from `min` to `max`. */
  slots?: boolean;
  /** How far apart the slots are, in minutes. */
  step?: number;
  /** The earliest time that is taken (`HH:mm`). */
  min?: string;
  /** The latest time that is taken (`HH:mm`). */
  max?: string;
  /** `HH:MM` by default, written as the `hourCycle` writes times. */
  placeholder?: string;
  clearable?: boolean;
  clearLabel?: string;
  /** Told whether the text typed was taken (null) or why not, each time it is committed (Enter, leaving the field). */
  onInputError?: (error: TimeInputError | null, text: string) => void;
  /** The button that opens the popover, and the popover's name. */
  openLabel?: string;
  /** The names of the columns, for screen readers. */
  hoursLabel?: string;
  minutesLabel?: string;
  secondsLabel?: string;
  periodLabel?: string;
  size?: 'sm' | 'md' | 'lg';
  /** The name of a hidden input that carries the value (`HH:mm` or `HH:mm:ss`) in a form. */
  name?: string;
  disabled?: boolean;
  invalid?: boolean;
  id?: string;
  /** The name of the field, where no `<Field>` labels it. */
  'aria-label'?: string;
  className?: string;
  ref?: Ref<HTMLInputElement>;
}

/**
 * A time of day, typed or picked. Typing is forgiving (`930`, `9:30`,
 * `9.30pm`); the text is read when it is committed (Enter, or leaving the
 * field) and written out in full. Text that is no time, or a time outside
 * `min`..`max`, marks the field invalid and is reported to `onInputError`.
 * Arrow Down or the clock opens the popover: columns of hours and minutes
 * (arrows move, Enter chooses and goes on to the next column), or, with
 * `slots`, a list of times a fixed step apart. The value is a string as a
 * native time input has it: `HH:mm`, 24-hour, '' for none.
 */
export function TimePicker({
  value,
  defaultValue,
  onChange,
  withSeconds = false,
  hourCycle = 24,
  amLabel = 'AM',
  pmLabel = 'PM',
  minuteStep = 5,
  secondStep = 5,
  slots = false,
  step = 30,
  min,
  max,
  placeholder,
  clearable = false,
  clearLabel = 'Clear',
  onInputError,
  openLabel = 'Choose a time',
  hoursLabel = 'Hours',
  minutesLabel = 'Minutes',
  secondsLabel = 'Seconds',
  periodLabel = 'AM or PM',
  size = 'md',
  name,
  disabled = false,
  invalid,
  id,
  'aria-label': ariaLabel,
  className,
  ref,
}: TimePickerProps) {
  const field = useField();
  const uid = useId();
  const popId = `${uid}-pop`;
  const optionId = (i: number) => `${uid}-opt-${i}`;
  const words = { am: amLabel, pm: pmLabel };
  const tail = (t: TimeOfDay) => `:${pad(t.minutes)}${withSeconds ? `:${pad(t.seconds)}` : ''}`;
  /** A time as the value has it. */
  const write = (t: TimeOfDay) => `${pad(t.hours)}${tail(t)}`;
  /** A time as it is shown. */
  const show = (t: TimeOfDay) =>
    hourCycle === 24 ? write(t) : `${t.hours % 12 || 12}${tail(t)} ${t.hours < 12 ? amLabel : pmLabel}`;

  const lo = readValue(min);
  const hi = readValue(max);
  const minS = lo ? secondsOf(lo) : 0;
  const maxS = hi ? secondsOf(hi) : DAY - 1;
  const allowed = (t: TimeOfDay) => secondsOf(t) >= minS && secondsOf(t) <= maxS;

  const [held, setHeld] = useControllable<string>(value, defaultValue ?? '');
  const read = readValue(held);
  const current = read && !withSeconds ? { ...read, seconds: 0 } : read;
  const stamp = current ? secondsOf(current) : null;
  const shown = current ? show(current) : '';
  const [text, setText] = useState(shown);
  const [textOf, setTextOf] = useState(shown);
  const [error, setError] = useState<TimeInputError | null>(null);
  // a new value from outside: the text follows it
  if (shown !== textOf) {
    setTextOf(shown);
    setText(shown);
    setError(null);
  }
  const [open, setOpenState] = useState(false);
  // slots: the row the arrows (or the pointer) went to; null while only typing
  const [moved, setMoved] = useState<number | null>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const focusPanel = useRef(false);
  const reveal = useRef(false); // scroll the active slot into view after the next render
  const tried = useRef<string | null>(null); // the text last committed: leaving the field does not read it again

  const bad = (invalid ?? field.invalid ?? false) || error !== null;
  const dirty = text !== shown;
  const pattern = `${hourCycle === 24 ? 'HH' : 'H'}:MM${withSeconds ? ':SS' : ''}${hourCycle === 24 ? '' : ` ${amLabel}`}`;

  const columnOptions: ColumnOptions = {
    withSeconds,
    hourCycle,
    minuteStep,
    secondStep,
    minS,
    maxS,
    labels: { hours: hoursLabel, minutes: minutesLabel, seconds: secondsLabel, period: periodLabel },
    am: amLabel,
    pm: pmLabel,
  };
  const columns = slots ? [] : buildColumns(current, columnOptions);

  const slotList: number[] = [];
  if (slots) {
    const by = Math.max(1, Math.floor(step)) * 60;
    for (let s = minS; s <= maxS; s += by) slotList.push(s);
  }
  const chosenSlot = stamp === null ? -1 : slotList.indexOf(stamp);
  const activeSlot = moved !== null && moved < slotList.length ? moved : chosenSlot;

  // On opening, the chosen slot is brought into view. The popover's content
  // is mounted a frame or so after `open` turns true, so look for the slot
  // until it is there (a few frames at most) rather than once.
  useEffect(() => {
    if (!open || !slots || !reveal.current) return;
    if (activeSlot < 0) {
      reveal.current = false;
      return;
    }
    let tries = 0;
    let frame = 0;
    const look = () => {
      const slot = document.getElementById(optionId(activeSlot));
      if (slot) {
        reveal.current = false;
        slot.scrollIntoView({ block: 'center' });
      } else if (tries++ < 10) frame = requestAnimationFrame(look);
    };
    frame = requestAnimationFrame(look);
    return () => cancelAnimationFrame(frame);
  });

  function change(next: TimeOfDay | null) {
    const v = next ? write(next) : '';
    setHeld(v);
    onChange?.(v);
  }

  /** Takes a time picked in the popover. */
  function take(next: TimeOfDay) {
    if (error) onInputError?.(null, show(next));
    setError(null);
    if (secondsOf(next) === stamp) setText(shown);
    else change(next);
  }

  function cellAt(column: number, index: number): HTMLElement | null {
    return (
      contentRef.current?.querySelector<HTMLElement>(`[data-column="${column}"] [data-index="${index}"]`) ??
      null
    );
  }

  function setOpen(next: boolean, focus = false) {
    if (next === open) return;
    if (next) {
      focusPanel.current = focus;
      reveal.current = true;
    } else {
      setMoved(null);
      if (contentRef.current?.contains(document.activeElement)) inputRef.current?.focus(); // back to the field
    }
    setOpenState(next);
  }

  /** What typed text stands for: a time (null for none), or why it is not taken. */
  function readText(typed: string): TimeOfDay | null | TimeInputError {
    const t = typed.trim();
    if (!t) return null;
    const parsed = parseTimeText(t, words);
    if (!parsed) return 'format';
    const time = withSeconds ? parsed : { ...parsed, seconds: 0 };
    return allowed(time) ? time : 'unavailable';
  }

  /** Reads the typed text; returns whether it was taken. */
  function commitText(): boolean {
    const t = text.trim();
    const got = readText(t);
    tried.current = text;
    if (typeof got === 'string') {
      setError(got);
      onInputError?.(got, t);
      return false;
    }
    setError(null);
    onInputError?.(null, t);
    if (got === null) {
      setText('');
      if (current) change(null);
    } else if (secondsOf(got) === stamp)
      setText(show(got)); // 930 → 09:30
    else change(got);
    return true;
  }

  function onInput(e: ChangeEvent<HTMLInputElement>) {
    const next = e.target.value;
    setText(next);
    setMoved(null);
    tried.current = null;
    if (error && typeof readText(next) !== 'string') setError(null);
  }

  function moveTo(index: number) {
    if (index < 0 || index >= slotList.length) return;
    reveal.current = true;
    setMoved(index);
  }

  function pickSlot(index: number) {
    const s = slotList[index];
    if (s === undefined) return;
    take(timeAt(s));
    setOpen(false);
  }

  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (isComposing(e)) return;
    const count = slotList.length;
    switch (e.key) {
      case 'ArrowDown':
      case 'ArrowUp': {
        if (!slots) {
          if (e.key === 'ArrowUp') return;
          e.preventDefault();
          // what was typed is taken first, so that the panel shows it
          const typed = dirty ? readText(text) : current;
          if (dirty) commitText();
          if (open) {
            const time = typeof typed === 'string' ? current : typed;
            cellAt(0, stopOf(buildColumns(time, columnOptions)[0]))?.focus();
          } else setOpen(true, true);
          return;
        }
        e.preventDefault();
        if (count === 0) return;
        const by = e.key === 'ArrowDown' ? 1 : -1;
        const end = by > 0 ? 0 : count - 1;
        if (!open) {
          setOpen(true);
          setMoved(chosenSlot >= 0 ? chosenSlot : end);
          return;
        }
        moveTo(activeSlot < 0 ? end : (activeSlot + by + count) % count);
        return;
      }
      case 'Home':
      case 'End': {
        if (!slots || !open || count === 0) return;
        e.preventDefault();
        moveTo(e.key === 'Home' ? 0 : count - 1);
        return;
      }
      case 'Enter': {
        if (slots && open && moved !== null) {
          e.preventDefault(); // the time, not the form
          pickSlot(moved);
          return;
        }
        if (dirty || error) {
          e.preventDefault();
          commitText();
        } else if (open) e.preventDefault();
        setOpen(false);
        return;
      }
      case 'Escape': {
        // an open popover closes first (the popover sees the key itself)
        if (!open && (dirty || error)) {
          e.preventDefault();
          setText(shown);
          if (error) onInputError?.(null, shown);
          setError(null);
        }
        return;
      }
      case 'Tab': {
        if (open) setOpen(false);
        return;
      }
    }
  }

  function onColumnKeyDown(e: KeyboardEvent<HTMLDivElement>, ci: number) {
    const column = columns[ci];
    if (!column) return;
    const at = e.target instanceof HTMLElement ? Number(e.target.dataset.index ?? -1) : -1;
    const count = column.cells.length;
    const enabled = (i: number) => !column.cells[i]?.disabled;
    switch (e.key) {
      case 'ArrowDown':
      case 'ArrowUp': {
        e.preventDefault();
        const by = e.key === 'ArrowDown' ? 1 : -1;
        cellAt(ci, stepIndex(count, enabled, at < 0 ? (by > 0 ? -1 : count) : at, by))?.focus();
        return;
      }
      case 'Home':
      case 'End': {
        e.preventDefault();
        cellAt(
          ci,
          e.key === 'Home' ? stepIndex(count, enabled, -1, 1) : stepIndex(count, enabled, count, -1),
        )?.focus();
        return;
      }
      case 'ArrowLeft':
      case 'ArrowRight': {
        e.preventDefault();
        const to = ci + (e.key === 'ArrowRight' ? 1 : -1);
        cellAt(to, stopOf(columns[to]))?.focus();
        return;
      }
      case 'Enter':
      case ' ': {
        e.preventDefault();
        const cell = column.cells[at];
        if (!cell || cell.disabled) return;
        take(cell.pick);
        if (ci === columns.length - 1) {
          setOpen(false);
          return;
        }
        // on to the next column, as it will be once this choice is in
        cellAt(ci + 1, stopOf(buildColumns(cell.pick, columnOptions)[ci + 1]))?.focus();
        return;
      }
    }
  }

  // A press on the field opens the popover; the focus stays in the text.
  function onFieldMouseDown(e: MouseEvent<HTMLDivElement>) {
    if (disabled || e.button !== 0) return;
    if (e.target instanceof Element && e.target.closest('button')) return;
    if (e.target !== inputRef.current) {
      e.preventDefault();
      inputRef.current?.focus();
    }
    setOpen(true);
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
      <input
        ref={(el) => {
          inputRef.current = el;
          if (typeof ref === 'function') ref(el);
          else if (ref) ref.current = el;
        }}
        id={id ?? field.id}
        type="text"
        role="combobox"
        inputMode={hourCycle === 24 ? 'numeric' : 'text'}
        aria-label={ariaLabel}
        aria-describedby={field.describedBy}
        aria-invalid={bad || undefined}
        aria-required={field.required || undefined}
        aria-haspopup={slots ? 'listbox' : 'dialog'}
        aria-expanded={open}
        aria-controls={open ? popId : undefined}
        aria-activedescendant={slots && open && activeSlot >= 0 ? optionId(activeSlot) : undefined}
        aria-autocomplete="none"
        autoComplete="off"
        spellCheck={false}
        disabled={disabled}
        placeholder={placeholder ?? pattern}
        value={text}
        onChange={onInput}
        onKeyDown={onKeyDown}
        onBlur={() => {
          if (dirty && tried.current !== text) commitText();
        }}
        data-mono="true"
        className={cx(fieldStyles.input, styles.input)}
      />
      <FieldEnd>
        {clearable && current && !disabled ? (
          <ClearButton
            label={clearLabel}
            onClear={() => {
              if (error) onInputError?.(null, '');
              setError(null);
              setText('');
              change(null);
              inputRef.current?.focus();
            }}
          />
        ) : null}
        <button
          type="button"
          className={styles.toggle}
          aria-label={openLabel}
          title={openLabel}
          aria-haspopup={slots ? 'listbox' : 'dialog'}
          aria-expanded={open}
          disabled={disabled}
          // with a list the focus stays in the text, which points at the active row
          onMouseDown={slots ? keepFocus : undefined}
          onClick={() => {
            if (slots) inputRef.current?.focus();
            setOpen(!open, !slots);
          }}
        >
          <Clock />
        </button>
      </FieldEnd>
      {name ? (
        <input type="hidden" name={name} value={current ? write(current) : ''} disabled={disabled} />
      ) : null}
    </div>
  );

  if (slots) {
    return (
      <PickerPopover
        open={open && !disabled}
        onOpenChange={(o) => setOpen(o)}
        anchor={anchor}
        anchorRef={wrapRef}
        contentRef={contentRef}
      >
        <PickerListbox id={popId} aria-label={openLabel}>
          {slotList.map((s, i) => (
            <PickerOptionRow
              key={s}
              id={optionId(i)}
              label={show(timeAt(s))}
              selected={i === chosenSlot}
              active={i === activeSlot}
              onPick={() => pickSlot(i)}
              onHover={() => setMoved(i)}
              className={styles.slot}
            />
          ))}
        </PickerListbox>
      </PickerPopover>
    );
  }

  return (
    <PickerPopover
      open={open && !disabled}
      onOpenChange={(o) => setOpen(o)}
      anchor={anchor}
      anchorRef={wrapRef}
      kind="panel"
      role="dialog"
      id={popId}
      aria-label={openLabel}
      contentRef={contentRef}
      onOpenAutoFocus={(e) => {
        e.preventDefault();
        // each column shows its chosen cell, in the middle where it can
        for (const column of contentRef.current?.querySelectorAll<HTMLElement>('[role="listbox"]') ?? []) {
          const chosen = column.querySelector<HTMLElement>('[aria-selected="true"]');
          if (chosen) column.scrollTop = chosen.offsetTop - (column.clientHeight - chosen.offsetHeight) / 2;
        }
        if (focusPanel.current) cellAt(0, stopOf(columns[0]))?.focus();
      }}
    >
      {/* a press on a cell chooses it and leaves the focus where it was */}
      <div className={styles.columns} onMouseDown={keepFocus}>
        {columns.map((column, ci) => {
          const stop = stopOf(column);
          return (
            <div
              key={column.id}
              role="listbox"
              aria-label={column.label}
              aria-orientation="vertical"
              data-column={ci}
              data-kind={column.id}
              className={styles.column}
              onKeyDown={(e) => onColumnKeyDown(e, ci)}
            >
              {column.cells.map((cell, i) => (
                <div
                  key={cell.key}
                  role="option"
                  aria-selected={cell.selected}
                  aria-disabled={cell.disabled || undefined}
                  tabIndex={i === stop ? 0 : -1}
                  data-index={i}
                  className={styles.cell}
                  onClick={() => {
                    if (!cell.disabled) take(cell.pick);
                  }}
                >
                  {cell.label}
                </div>
              ))}
            </div>
          );
        })}
      </div>
    </PickerPopover>
  );
}
