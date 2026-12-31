import { CalendarDays, CalendarRange as CalendarRangeIcon, ChevronsUpDown } from 'lucide-react';
import {
  type ChangeEvent,
  type KeyboardEvent,
  type MouseEvent,
  type Ref,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import {
  addMonths,
  type DayLimits,
  endOfDay,
  formatISODate,
  formatTime,
  isDayDisabled,
  isSameDay,
  monthsBetween,
  parseDateTime,
  parseISODate,
  parseTime,
  startOfDay,
  startOfMonth,
  type Weekday,
  withTimeOf,
} from '../utils/dateMath';
import { useIndicator } from '../utils/useIndicator';
import { Button } from './Button';
import { Calendar, type CalendarRange } from './Calendar';
import styles from './DatePicker.module.css';
import { useField } from './Field';
import fieldStyles from './Input.module.css';
import { ClearButton, FieldEnd, isComposing, PickerPopover, useControllable } from './PickerParts';

/** Why typed text was not taken: not a date (`format`), or a day that may not be chosen (`unavailable`). */
export type DateInputError = 'format' | 'unavailable';

interface CalendarOptions extends DayLimits {
  /** The first day of a week: 0 Sunday … 6 Saturday. Monday by default. */
  weekStartsOn?: Weekday;
  /** For the names of months and days; the browser's by default. */
  locale?: string;
  /** Today, which the calendar marks; the current day by default. */
  today?: Date;
  prevLabel?: string;
  nextLabel?: string;
}

export interface DatePickerProps extends CalendarOptions {
  /** The date (local time); null for none. Leave undefined to let the picker keep it. */
  value?: Date | null;
  defaultValue?: Date | null;
  onChange?: (value: Date | null) => void;
  /** A time too: typed `YYYY-MM-DD HH:MM`, and set under the calendar. */
  withTime?: boolean;
  /** The time a date gets when it is chosen before any time (`HH:MM`). */
  defaultTime?: string;
  /** How far the arrow keys move the time, in minutes. */
  minuteStep?: number;
  /** `YYYY-MM-DD` (with `HH:MM` when `withTime`) by default. */
  placeholder?: string;
  clearable?: boolean;
  clearLabel?: string;
  /** Told whether the text typed was taken (null) or why not, each time it is committed (Enter, leaving the field). */
  onInputError?: (error: DateInputError | null, text: string) => void;
  /** The button that opens the calendar, and the calendar's name. */
  openLabel?: string;
  timeLabel?: string;
  size?: 'sm' | 'md' | 'lg';
  /** The name of a hidden input that carries the value (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`) in a form. */
  name?: string;
  disabled?: boolean;
  invalid?: boolean;
  id?: string;
  'aria-label'?: string;
  className?: string;
  ref?: Ref<HTMLInputElement>;
}

const MIDNIGHT = { hours: 0, minutes: 0 };
const timeOf = (d: Date) => ({ hours: d.getHours(), minutes: d.getMinutes() });

/** Focuses the day in the calendar's tab order (the chosen one, or today). */
function focusDayIn(root: Element | null) {
  root?.querySelector<HTMLElement>('button[data-day][tabindex="0"]')?.focus({ preventScroll: true });
}

/**
 * A date (and, with `withTime`, a time) typed as `YYYY-MM-DD` or picked on
 * a calendar. The text is read when it is committed (Enter, or leaving the
 * field); text that is not a date, or a day that may not be chosen, marks
 * the field invalid and is reported to `onInputError`. Arrow Down or the
 * calendar button opens the calendar with the focus on its days. Values are
 * plain `Date` objects in local time (a date alone is its local midnight).
 */
export function DatePicker({
  value,
  defaultValue,
  onChange,
  withTime = false,
  defaultTime = '00:00',
  minuteStep = 5,
  placeholder = withTime ? 'YYYY-MM-DD HH:MM' : 'YYYY-MM-DD',
  clearable = false,
  clearLabel = 'Clear',
  onInputError,
  openLabel = 'Choose a date',
  timeLabel = 'Time',
  min,
  max,
  isDisabled,
  weekStartsOn,
  locale,
  today,
  prevLabel,
  nextLabel,
  size = 'md',
  name,
  disabled = false,
  invalid,
  id,
  'aria-label': ariaLabel,
  className,
  ref,
}: DatePickerProps) {
  const field = useField();
  const uid = useId();
  const limits: DayLimits = { min, max, isDisabled };
  const format = (d: Date) => (withTime ? `${formatISODate(d)} ${formatTime(d)}` : formatISODate(d));
  const baseTime = parseTime(defaultTime) ?? MIDNIGHT;

  const [current, setCurrent] = useControllable<Date | null>(value, defaultValue ?? null);
  const stamp = current ? current.getTime() : null;
  const [text, setText] = useState(() => (current ? format(current) : ''));
  const [textOf, setTextOf] = useState(stamp);
  const [error, setError] = useState<DateInputError | null>(null);
  const [timeText, setTimeText] = useState(() => (current ? formatTime(current) : defaultTime));
  const [timeBad, setTimeBad] = useState(false);
  // a new value from outside: the text follows it
  if (stamp !== textOf) {
    setTextOf(stamp);
    setText(current ? format(current) : '');
    setTimeText(current ? formatTime(current) : defaultTime);
    setError(null);
    setTimeBad(false);
  }
  const [open, setOpenState] = useState(false);
  const [month, setMonth] = useState(() => startOfMonth(current ?? today ?? new Date()));
  const wrapRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const timeRef = useRef<HTMLInputElement>(null);
  const focusCalendar = useRef(false);

  const bad = (invalid ?? field.invalid ?? false) || error !== null;
  const dirty = text !== (current ? format(current) : '');

  function change(next: Date | null) {
    setCurrent(next);
    onChange?.(next);
  }

  function setOpen(next: boolean, focus = false) {
    if (next === open) return;
    if (next) {
      const typed = withTime ? parseDateTime(text) : parseISODate(text);
      setMonth(startOfMonth(typed ?? current ?? today ?? new Date()));
      focusCalendar.current = focus;
    } else if (contentRef.current?.contains(document.activeElement)) {
      inputRef.current?.focus(); // the focus was in the calendar: back to the field
    }
    setOpenState(next);
  }

  /** Reads the typed text; returns whether it was taken. */
  function commitText(): boolean {
    const t = text.trim();
    if (!t) {
      setError(null);
      onInputError?.(null, '');
      if (current) change(null);
      return true;
    }
    const parsed = withTime ? parseDateTime(t, current ? timeOf(current) : baseTime) : parseISODate(t);
    const problem: DateInputError | null = !parsed
      ? 'format'
      : isDayDisabled(parsed, limits)
        ? 'unavailable'
        : null;
    setError(problem);
    onInputError?.(problem, t);
    if (!parsed || problem) return false;
    if (current && parsed.getTime() === current.getTime())
      setText(format(parsed)); // 2026-1-5 → 2026-01-05
    else change(parsed);
    return true;
  }

  function onInput(e: ChangeEvent<HTMLInputElement>) {
    const next = e.target.value;
    setText(next);
    const parsed = withTime ? parseDateTime(next) : parseISODate(next);
    if (parsed && error && !isDayDisabled(parsed, limits)) setError(null);
    if (parsed && open) setMonth(startOfMonth(parsed)); // the calendar shows what is being typed
  }

  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (isComposing(e)) return;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (open) focusDayIn(contentRef.current);
      else setOpen(true, true);
    } else if (e.key === 'Enter') {
      if (dirty || error) {
        e.preventDefault(); // the date, not the form
        commitText();
      }
      setOpen(false);
    } else if (e.key === 'Escape') {
      if (!open && (dirty || error)) {
        e.preventDefault();
        setText(current ? format(current) : '');
        setError(null);
      }
    }
  }

  function onFieldMouseDown(e: MouseEvent<HTMLDivElement>) {
    if (disabled || e.button !== 0) return;
    if (e.target instanceof Element && e.target.closest('button')) return;
    if (e.target !== inputRef.current) {
      e.preventDefault();
      inputRef.current?.focus();
    }
    setOpen(true);
  }

  function pickDay(day: Date) {
    const t = withTime ? (parseTime(timeText) ?? (current ? timeOf(current) : baseTime)) : MIDNIGHT;
    change(withTime ? withTimeOf(day, t) : day);
    setError(null);
    if (withTime) timeRef.current?.focus();
    else setOpen(false);
  }

  function commitTime(textValue = timeText): boolean {
    const t = parseTime(textValue);
    setTimeBad(!t);
    if (!t) return false;
    setTimeText(`${String(t.hours).padStart(2, '0')}:${String(t.minutes).padStart(2, '0')}`);
    if (current) {
      const next = withTimeOf(current, t);
      if (next.getTime() !== current.getTime()) change(next);
    }
    return true;
  }

  function onTimeKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (isComposing(e)) return;
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      const t = parseTime(timeText) ?? (current ? timeOf(current) : baseTime);
      const step = e.shiftKey ? 60 : Math.max(1, minuteStep);
      const total = t.hours * 60 + t.minutes;
      // to the next whole step: 14:07 goes up to 14:10 and down to 14:05
      const moved =
        e.key === 'ArrowUp' ? (Math.floor(total / step) + 1) * step : (Math.ceil(total / step) - 1) * step;
      const m = ((moved % 1440) + 1440) % 1440;
      const next = `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
      setTimeText(next);
      commitTime(next);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (commitTime()) setOpen(false);
    }
  }

  const hidden = current
    ? withTime
      ? `${formatISODate(current)}T${formatTime(current)}`
      : formatISODate(current)
    : '';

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
        inputMode="numeric"
        aria-label={ariaLabel}
        aria-describedby={field.describedBy}
        aria-invalid={bad || undefined}
        aria-required={field.required || undefined}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? `${uid}-dialog` : undefined}
        aria-autocomplete="none"
        autoComplete="off"
        spellCheck={false}
        disabled={disabled}
        placeholder={placeholder}
        value={text}
        onChange={onInput}
        onKeyDown={onKeyDown}
        onBlur={() => {
          if (dirty) commitText();
        }}
        data-mono="true"
        className={cx(fieldStyles.input, styles.input)}
      />
      <FieldEnd>
        {clearable && current && !disabled ? (
          <ClearButton
            label={clearLabel}
            onClear={() => {
              change(null);
              setText('');
              setError(null);
              inputRef.current?.focus();
            }}
          />
        ) : null}
        <button
          type="button"
          className={styles.toggle}
          aria-label={openLabel}
          title={openLabel}
          aria-haspopup="dialog"
          aria-expanded={open}
          disabled={disabled}
          onClick={() => setOpen(!open, true)}
        >
          <CalendarDays />
        </button>
      </FieldEnd>
      {name ? <input type="hidden" name={name} value={hidden} disabled={disabled} /> : null}
    </div>
  );

  return (
    <PickerPopover
      open={open && !disabled}
      onOpenChange={(o) => setOpen(o)}
      anchor={anchor}
      anchorRef={wrapRef}
      kind="panel"
      role="dialog"
      id={`${uid}-dialog`}
      aria-label={openLabel}
      contentRef={contentRef}
      onOpenAutoFocus={(e) => {
        e.preventDefault();
        if (focusCalendar.current) focusDayIn(e.target instanceof Element ? e.target : null);
      }}
    >
      <div className={styles.panel}>
        <Calendar
          value={current ? startOfDay(current) : null}
          onChange={pickDay}
          month={month}
          onMonthChange={setMonth}
          min={min}
          max={max}
          isDisabled={isDisabled}
          weekStartsOn={weekStartsOn}
          locale={locale}
          today={today}
          prevLabel={prevLabel}
          nextLabel={nextLabel}
        />
        {withTime ? (
          <div className={styles.time}>
            <label htmlFor={`${uid}-time`} className={styles.timeLabel}>
              {timeLabel}
            </label>
            <span
              data-size="sm"
              data-invalid={timeBad || undefined}
              className={cx(fieldStyles.wrap, styles.timeField)}
            >
              <input
                ref={timeRef}
                id={`${uid}-time`}
                type="text"
                inputMode="numeric"
                aria-invalid={timeBad || undefined}
                autoComplete="off"
                spellCheck={false}
                placeholder="HH:MM"
                value={timeText}
                onChange={(e) => {
                  setTimeText(e.target.value);
                  if (timeBad && parseTime(e.target.value)) setTimeBad(false);
                }}
                onKeyDown={onTimeKeyDown}
                onBlur={() => commitTime()}
                data-mono="true"
                className={fieldStyles.input}
              />
            </span>
          </div>
        ) : null}
      </div>
    </PickerPopover>
  );
}

/** A range of instants, both ends included. */
export interface DateRange {
  start: Date;
  end: Date;
}

export interface DateRangePreset {
  label: string;
  /** The range, or a function that works it out when the preset is chosen ("the last 24 hours" from now). */
  range: DateRange | (() => DateRange);
}

export interface DateRangePickerProps extends CalendarOptions {
  /** The range; null for none. Leave undefined to let the picker keep it. */
  value?: DateRange | null;
  defaultValue?: DateRange | null;
  onChange?: (range: DateRange | null) => void;
  /** Ranges one click away, listed beside the calendar. */
  presets?: readonly DateRangePreset[];
  /** Changes wait for Apply (Cancel, Escape or a click outside drop them); otherwise a complete range is taken at once. */
  confirm?: boolean;
  applyLabel?: string;
  cancelLabel?: string;
  presetsLabel?: string;
  /**
   * One month or two side by side (the default; on a phone one above the
   * other). Two fall back to one where the layer has no room for them: it
   * would scroll (a narrow window, a field in a dialog on a phone).
   */
  months?: 1 | 2;
  /** In the field while there is no range. */
  placeholder?: string;
  /** How the field writes a range; `YYYY-MM-DD – YYYY-MM-DD` (with times where the range is not whole days) by default. */
  formatRange?: (range: DateRange) => string;
  clearable?: boolean;
  clearLabel?: string;
  /** The calendar's name, for screen readers. */
  dialogLabel?: string;
  size?: 'sm' | 'md' | 'lg';
  /** The name of a hidden input that carries the range in a form, as an ISO interval (`start/end`, local time). */
  name?: string;
  disabled?: boolean;
  invalid?: boolean;
  id?: string;
  'aria-label'?: string;
  className?: string;
}

const resolve = (p: DateRangePreset): DateRange => (typeof p.range === 'function' ? p.range() : p.range);
const sameRange = (a: DateRange, b: DateRange) =>
  a.start.getTime() === b.start.getTime() && a.end.getTime() === b.end.getTime();

/** Whether the range is whole days: from a midnight to the last millisecond of a day. */
function wholeDays(r: DateRange): boolean {
  return r.start.getTime() === startOfDay(r.start).getTime() && r.end.getTime() === endOfDay(r.end).getTime();
}

/** `YYYY-MM-DD – YYYY-MM-DD`, one date for a single day, times where the range is not whole days. */
export function formatDateRange(r: DateRange): string {
  if (wholeDays(r)) {
    return isSameDay(r.start, r.end)
      ? formatISODate(r.start)
      : `${formatISODate(r.start)} – ${formatISODate(r.end)}`;
  }
  const at = (d: Date) => `${formatISODate(d)} ${formatTime(d)}`;
  return `${at(r.start)} – ${at(r.end)}`;
}

const isoLocal = (d: Date) => `${formatISODate(d)}T${formatTime(d)}`;

interface Draft {
  days: CalendarRange | null;
  /** The range as it would be taken (a preset's own instants, or whole days). */
  range: DateRange | null;
  preset: number | null;
}

/** The presets beside the calendar, a pill sliding to the chosen one. */
function PresetList({
  label,
  presets,
  chosen,
  onChoose,
}: {
  label: string;
  presets: readonly DateRangePreset[];
  chosen: number | null;
  onChoose: (index: number) => void;
}) {
  const ref = useIndicator<HTMLDivElement>('[aria-pressed="true"]', chosen, 'y');
  return (
    <div ref={ref} role="group" aria-label={label} className={styles.presets}>
      <span className={styles.pill} aria-hidden />
      {presets.map((p, i) => (
        <button
          key={p.label}
          type="button"
          aria-pressed={chosen === i}
          className={styles.preset}
          onClick={() => onChoose(i)}
        >
          {p.label}
        </button>
      ))}
    </div>
  );
}

/**
 * A range of dates: a field that writes it out, and under it a panel with
 * presets ("Last 7 days") beside two months. Days picked on the calendar
 * give whole days (from the first one's midnight to the last one's
 * 23:59:59.999); presets give whatever they compute. With `confirm`, the
 * choice waits for Apply.
 */
export function DateRangePicker({
  value,
  defaultValue,
  onChange,
  presets,
  confirm = false,
  applyLabel = 'Apply',
  cancelLabel = 'Cancel',
  presetsLabel = 'Presets',
  months = 2,
  placeholder = 'Choose dates',
  formatRange = formatDateRange,
  clearable = false,
  clearLabel = 'Clear',
  dialogLabel = 'Choose dates',
  min,
  max,
  isDisabled,
  weekStartsOn,
  locale,
  today,
  prevLabel,
  nextLabel,
  size = 'md',
  name,
  disabled = false,
  invalid,
  id,
  'aria-label': ariaLabel,
  className,
}: DateRangePickerProps) {
  const field = useField();
  const uid = useId();
  const bad = invalid ?? field.invalid ?? false;
  const [current, setCurrent] = useControllable<DateRange | null>(value, defaultValue ?? null);
  // the preset the value came from, while the value is still what it gave
  const [fromPreset, setFromPreset] = useState<{ index: number; range: DateRange } | null>(null);
  const [open, setOpenState] = useState(false);
  const [draft, setDraft] = useState<Draft>({ days: null, range: null, preset: null });
  const [month, setMonth] = useState(() => startOfMonth(today ?? new Date()));
  const wrapRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  // Two months where they fit; one where the layer is held smaller than
  // two (it would scroll). The size two took is kept: the next opening
  // starts with one at once while the window is smaller than that.
  const [narrow, setNarrow] = useState(false);
  const [contentEl, setContentEl] = useState<HTMLDivElement | null>(null);
  const setContent = useCallback((node: HTMLDivElement | null) => {
    contentRef.current = node;
    setContentEl(node);
  }, []);
  const twoNeed = useRef({ width: 0, height: 0 });
  const refocus = useRef(false);
  const shownMonths = months === 2 && narrow ? 1 : months;

  // which preset the value is: the one it was taken from, else one that gives the same range now
  let presetIndex: number | null = null;
  if (current && fromPreset && sameRange(fromPreset.range, current)) presetIndex = fromPreset.index;
  else if (current && presets) {
    const i = presets.findIndex((p) => sameRange(resolve(p), current));
    if (i >= 0) presetIndex = i;
  }
  const presetLabel = presetIndex === null ? null : (presets?.[presetIndex]?.label ?? null);

  /** Shows the range with its end in the last month on view. */
  function monthFor(r: { start: Date; end: Date | null } | null, count: number = shownMonths): Date {
    if (!r) return startOfMonth(today ?? new Date());
    const end = r.end ?? r.start;
    if (count > 1 && monthsBetween(r.start, end) >= 1) return addMonths(startOfMonth(end), -(count - 1));
    return startOfMonth(r.start);
  }

  function daysOf(r: DateRange): CalendarRange {
    return { start: startOfDay(r.start), end: startOfDay(r.end) };
  }

  function setOpen(next: boolean) {
    if (next === open) return;
    if (next) {
      // a window with the room two took (less the layer's margins): two again
      const need = twoNeed.current;
      const tight =
        months === 2 && (window.innerWidth - 16 < need.width || window.innerHeight - 16 < need.height);
      setNarrow(tight);
      setDraft({ days: current ? daysOf(current) : null, range: current, preset: presetIndex });
      setMonth(monthFor(current, months === 2 && tight ? 1 : months));
    } else if (contentRef.current?.contains(document.activeElement)) {
      triggerRef.current?.focus();
    }
    setOpenState(next);
  }

  function take(r: DateRange | null, preset: number | null) {
    setCurrent(r);
    setFromPreset(r && preset !== null ? { index: preset, range: r } : null);
    onChange?.(r);
  }

  function choosePreset(i: number) {
    const p = presets?.[i];
    if (!p) return;
    const r = resolve(p);
    if (!confirm) {
      take(r, i);
      setOpen(false);
      return;
    }
    setDraft({ days: daysOf(r), range: r, preset: i });
    setMonth(monthFor(r));
  }

  function chooseDays(days: CalendarRange) {
    const r = days.end ? { start: startOfDay(days.start), end: endOfDay(days.end) } : null;
    if (r && !confirm) {
      take(r, null);
      setOpen(false);
      return;
    }
    setDraft({ days, range: r, preset: null });
  }

  function apply() {
    if (!draft.range) return;
    take(draft.range, draft.preset);
    setOpen(false);
  }

  // Open with two months: when the layer is held smaller than what they
  // need (it would scroll), one is shown instead.
  useEffect(() => {
    const el = contentEl;
    if (!open || months !== 2 || narrow || !el || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => {
      const wide = el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1;
      const tall = el.clientHeight > 0 && el.scrollHeight > el.clientHeight + 1;
      if (!wide && !tall) return;
      twoNeed.current = { width: el.scrollWidth, height: el.scrollHeight };
      refocus.current = el.contains(document.activeElement);
      setNarrow(true);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [open, months, narrow, contentEl]);
  // the day that had the focus may have gone with the second month: the focus goes to the day in the tab order
  useLayoutEffect(() => {
    if (!refocus.current) return;
    refocus.current = false;
    if (!contentRef.current?.contains(document.activeElement)) focusDayIn(contentRef.current);
  }, [narrow]);

  function onTriggerKeyDown(e: KeyboardEvent<HTMLButtonElement>) {
    if (e.key === 'ArrowDown' && !open) {
      e.preventDefault();
      setOpen(true);
    }
  }

  const text = current ? formatRange(current) : null;
  const valueId = `${uid}-value`;

  const anchor = (
    <div
      ref={wrapRef}
      data-size={size}
      data-invalid={bad || undefined}
      data-disabled={disabled || undefined}
      data-open={open || undefined}
      className={cx(fieldStyles.wrap, styles.field, styles.rangeField, className)}
    >
      <button
        ref={triggerRef}
        id={id ?? field.id}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={ariaLabel}
        aria-describedby={[valueId, field.describedBy].filter(Boolean).join(' ')}
        aria-invalid={bad || undefined}
        disabled={disabled}
        className={styles.trigger}
        onClick={() => setOpen(!open)}
        onKeyDown={onTriggerKeyDown}
      >
        <span className={cx(fieldStyles.affix, styles.triggerIcon)} aria-hidden>
          <CalendarRangeIcon />
        </span>
        <span id={valueId} className={styles.triggerText} title={text ?? undefined}>
          {presetLabel ? <span className={styles.presetName}>{presetLabel}</span> : null}
          {text ? (
            <span className={cx(styles.rangeText, presetLabel && styles.rangeTextAside)}>{text}</span>
          ) : (
            <span className={styles.placeholder}>{placeholder}</span>
          )}
        </span>
      </button>
      <FieldEnd>
        {clearable && current && !disabled ? (
          <ClearButton
            label={clearLabel}
            onClear={() => {
              take(null, null);
              triggerRef.current?.focus();
            }}
          />
        ) : null}
        <ChevronsUpDown aria-hidden />
      </FieldEnd>
      {name ? (
        <input
          type="hidden"
          name={name}
          value={current ? `${isoLocal(current.start)}/${isoLocal(current.end)}` : ''}
          disabled={disabled}
        />
      ) : null}
    </div>
  );

  return (
    <PickerPopover
      open={open && !disabled}
      onOpenChange={setOpen}
      anchor={anchor}
      anchorRef={wrapRef}
      kind="panel"
      role="dialog"
      aria-label={dialogLabel}
      contentRef={setContent}
      onOpenAutoFocus={(e) => {
        e.preventDefault();
        focusDayIn(e.target instanceof Element ? e.target : null);
      }}
    >
      <div className={styles.rangePanel}>
        {presets?.length ? (
          <PresetList label={presetsLabel} presets={presets} chosen={draft.preset} onChoose={choosePreset} />
        ) : null}
        <div className={styles.rangeMain}>
          <Calendar
            mode="range"
            months={shownMonths}
            value={draft.days}
            onChange={chooseDays}
            month={month}
            onMonthChange={setMonth}
            min={min}
            max={max}
            isDisabled={isDisabled}
            weekStartsOn={weekStartsOn}
            locale={locale}
            today={today}
            prevLabel={prevLabel}
            nextLabel={nextLabel}
          />
          {confirm ? (
            <div className={styles.footer}>
              <span className={styles.draft} aria-live="polite">
                {draft.range
                  ? formatRange(draft.range)
                  : draft.days
                    ? `${formatISODate(draft.days.start)} – …`
                    : ''}
              </span>
              <Button size="sm" variant="ghost" onClick={() => setOpen(false)}>
                {cancelLabel}
              </Button>
              <Button size="sm" variant="primary" disabled={!draft.range} onClick={apply}>
                {applyLabel}
              </Button>
            </div>
          ) : null}
        </div>
      </div>
    </PickerPopover>
  );
}
