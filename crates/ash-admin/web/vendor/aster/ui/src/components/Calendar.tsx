import { ChevronLeft, ChevronRight } from 'lucide-react';
import { type KeyboardEvent, useEffect, useId, useRef, useState } from 'react';

import { cx } from '../utils/cx';
import {
  addDays,
  addMonths,
  clampDay,
  compareDays,
  type DayLimits,
  endOfMonth,
  endOfWeek,
  formatISODate,
  isDayBetween,
  isDayDisabled,
  isSameDay,
  isSameMonth,
  monthGrid,
  monthsBetween,
  orderDays,
  startOfDay,
  startOfMonth,
  startOfWeek,
  type Weekday,
  weekdayNames,
} from '../utils/dateMath';
import styles from './Calendar.module.css';
import { useControllable } from './PickerParts';

/** A range of days being chosen: `end` is null until its second day is picked. */
export interface CalendarRange {
  start: Date;
  end: Date | null;
}

interface CalendarCommonProps extends DayLimits {
  /** The (first) month shown; any day of it. Leave undefined to let the calendar move by itself. */
  month?: Date;
  /** The month shown first; by default the month of the value, or of today. */
  defaultMonth?: Date;
  onMonthChange?: (month: Date) => void;
  /** One month, or two side by side. */
  months?: 1 | 2;
  /** The first day of a week: 0 Sunday … 6 Saturday. Monday by default. */
  weekStartsOn?: Weekday;
  /** For the names of months and days (`'zh-TW'`, `'ko'`); the browser's by default. */
  locale?: string;
  /** Today, which is marked; the current day by default. */
  today?: Date;
  /** Days of the months before and after, to fill the first and last weeks. By default with one month only. */
  outsideDays?: boolean;
  prevLabel?: string;
  nextLabel?: string;
  /** What the calendar is for, for screen readers. */
  'aria-label'?: string;
  className?: string;
}

export interface CalendarSingleProps extends CalendarCommonProps {
  mode?: 'single';
  /** The chosen day; null for none. Leave undefined to let the calendar keep it. */
  value?: Date | null;
  defaultValue?: Date | null;
  onChange?: (day: Date) => void;
}

export interface CalendarRangeProps extends CalendarCommonProps {
  mode: 'range';
  /** The chosen range; null for none. Leave undefined to let the calendar keep it. */
  value?: CalendarRange | null;
  defaultValue?: CalendarRange | null;
  /** Called on each pick: first with the start (`end` null), then with both, in order. */
  onChange?: (range: CalendarRange) => void;
}

export type CalendarProps = CalendarSingleProps | CalendarRangeProps;

/** The month to show first for a value. */
function monthFor(props: CalendarProps, today: Date): Date {
  if (props.defaultMonth) return startOfMonth(props.defaultMonth);
  if (props.mode === 'range') {
    const r = props.value ?? props.defaultValue;
    if (!r) return startOfMonth(today);
    // with two months, the end goes in the second when it is in a later month
    if (r.end && (props.months ?? 1) > 1 && monthsBetween(r.start, r.end) >= 1) {
      return addMonths(startOfMonth(r.end), -1);
    }
    return startOfMonth(r.start);
  }
  return startOfMonth(props.value ?? props.defaultValue ?? today);
}

/**
 * A month of days to choose from: one day, or a range (a start, an end, the
 * span between them previewed as the pointer or the focus moves). Arrows move
 * by day and week, Page Up and Down by month (with Shift by year), Home and
 * End to the ends of the week; Enter or Space chooses. Dates are plain
 * `Date` objects in local time, each day its local midnight; no date library
 * is involved, and the names of months and days come from `Intl`.
 */
export function Calendar(props: CalendarProps) {
  const {
    months = 1,
    weekStartsOn = 1,
    locale,
    min,
    max,
    isDisabled,
    outsideDays = months === 1,
    prevLabel = 'Previous month',
    nextLabel = 'Next month',
    className,
  } = props;
  const limits: DayLimits = { min, max, isDisabled };
  const isRange = props.mode === 'range';
  const uid = useId();
  const rootRef = useRef<HTMLDivElement>(null);
  const refocus = useRef(false);

  const [now] = useState(() => new Date());
  const today = props.today ?? now;

  const [single, setSingle] = useControllable<Date | null>(
    props.mode === 'range' ? undefined : props.value,
    props.mode === 'range' ? null : (props.defaultValue ?? null),
  );
  const [range, setRange] = useControllable<CalendarRange | null>(
    props.mode === 'range' ? props.value : undefined,
    props.mode === 'range' ? (props.defaultValue ?? null) : null,
  );
  const [ownMonth, setOwnMonth] = useState(() => monthFor(props, today));
  const month = props.month ? startOfMonth(props.month) : ownMonth;
  const lastShown = endOfMonth(addMonths(month, months - 1));
  const [focusDay, setFocusDay] = useState<Date | null>(null);
  const [hover, setHover] = useState<Date | null>(null);
  const [direction, setDirection] = useState<'prev' | 'next' | null>(null);

  const shows = (d: Date) => compareDays(d, month) >= 0 && compareDays(d, lastShown) <= 0;
  const chosen = isRange ? range?.start : single;
  // the day in the tab order: the one last focused, else the chosen one, today, the 1st
  const tabDay =
    [focusDay, chosen, isRange ? range?.end : null, today].find((d): d is Date => !!d && shows(d)) ?? month;

  // After the keyboard moved the focus (maybe to another month), focus that day.
  useEffect(() => {
    if (!refocus.current) return;
    refocus.current = false;
    rootRef.current
      ?.querySelector<HTMLElement>(`[data-day="${formatISODate(tabDay)}"]:not([data-outside])`)
      ?.focus();
  });

  function showMonth(next: Date) {
    const first = startOfMonth(next);
    if (compareDays(first, month) === 0) return;
    setDirection(compareDays(first, month) > 0 ? 'next' : 'prev');
    setOwnMonth(first);
    props.onMonthChange?.(first);
  }

  /** Makes the day visible: it moves the months only as far as needed. */
  function reveal(day: Date) {
    if (compareDays(day, month) < 0) showMonth(day);
    else if (compareDays(day, lastShown) > 0) showMonth(addMonths(startOfMonth(day), -(months - 1)));
  }

  function choose(day: Date) {
    if (isDayDisabled(day, limits)) return;
    setFocusDay(day);
    reveal(day);
    if (props.mode === 'range') {
      let next: CalendarRange = { start: day, end: null };
      if (range && !range.end) {
        const [start, end] = orderDays(range.start, day);
        next = { start, end };
      }
      setRange(next);
      setHover(null);
      props.onChange?.(next);
    } else {
      setSingle(day);
      props.onChange?.(day);
    }
  }

  function onKeyDown(e: KeyboardEvent<HTMLTableElement>) {
    let next: Date;
    switch (e.key) {
      case 'ArrowLeft':
        next = addDays(tabDay, -1);
        break;
      case 'ArrowRight':
        next = addDays(tabDay, 1);
        break;
      case 'ArrowUp':
        next = addDays(tabDay, -7);
        break;
      case 'ArrowDown':
        next = addDays(tabDay, 7);
        break;
      case 'PageUp':
        next = addMonths(tabDay, e.shiftKey ? -12 : -1);
        break;
      case 'PageDown':
        next = addMonths(tabDay, e.shiftKey ? 12 : 1);
        break;
      case 'Home':
        next = startOfWeek(tabDay, weekStartsOn);
        break;
      case 'End':
        next = endOfWeek(tabDay, weekStartsOn);
        break;
      default:
        return;
    }
    e.preventDefault();
    next = clampDay(next, min, max);
    setFocusDay(next);
    reveal(next);
    if (isRange && range && !range.end) setHover(next);
    refocus.current = true;
  }

  // the span drawn between start and end, or start and the day pointed at
  const spanEnd = isRange && range ? (range.end ?? hover) : null;
  const span = range && spanEnd && !isSameDay(range.start, spanEnd) ? orderDays(range.start, spanEnd) : null;
  const previewing = isRange && !!range && !range.end;

  const caption = new Intl.DateTimeFormat(locale, { month: 'long', year: 'numeric' });
  const dayName = new Intl.DateTimeFormat(locale, {
    weekday: 'long',
    year: 'numeric',
    month: 'long',
    day: 'numeric',
  });
  const shortNames = weekdayNames(locale, weekStartsOn, 'short');
  const longNames = weekdayNames(locale, weekStartsOn, 'long');

  return (
    <div
      ref={rootRef}
      role="group"
      aria-label={props['aria-label']}
      data-months={months}
      data-mode={isRange ? 'range' : 'single'}
      className={cx(styles.root, className)}
    >
      {Array.from({ length: months }, (_, mi) => {
        const m = addMonths(month, mi);
        const captionId = `${uid}-caption-${mi}`;
        return (
          <div key={mi} className={styles.month}>
            <div className={styles.header}>
              {mi === 0 ? (
                <button
                  type="button"
                  className={styles.nav}
                  aria-label={prevLabel}
                  title={prevLabel}
                  disabled={!!min && compareDays(addDays(month, -1), min) < 0}
                  onClick={() => showMonth(addMonths(month, -1))}
                >
                  <ChevronLeft />
                </button>
              ) : (
                <span className={styles.navSpace} />
              )}
              <div id={captionId} className={styles.caption} aria-live="polite">
                {caption.format(m)}
              </div>
              {mi === months - 1 ? (
                <button
                  type="button"
                  className={styles.nav}
                  aria-label={nextLabel}
                  title={nextLabel}
                  disabled={!!max && compareDays(addDays(lastShown, 1), max) > 0}
                  onClick={() => showMonth(addMonths(month, 1))}
                >
                  <ChevronRight />
                </button>
              ) : (
                <span className={styles.navSpace} />
              )}
            </div>
            <table
              role="grid"
              aria-labelledby={captionId}
              className={styles.grid}
              onKeyDown={onKeyDown}
              onPointerLeave={() => setHover(null)}
            >
              <thead>
                <tr>
                  {shortNames.map((n, i) => (
                    <th key={i} scope="col" abbr={longNames[i]} className={styles.weekday}>
                      {n}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody key={formatISODate(m)} data-direction={direction ?? undefined} className={styles.weeks}>
                {monthGrid(m.getFullYear(), m.getMonth(), weekStartsOn).map((week, wi) => (
                  <tr key={wi}>
                    {week.map((day) => {
                      const iso = formatISODate(day);
                      const outside = !isSameMonth(day, m);
                      if (outside && !outsideDays) return <td key={iso} className={styles.blank} />;
                      const disabled = isDayDisabled(day, limits);
                      const isStart = isRange && isSameDay(day, range?.start);
                      const isEnd = isRange && isSameDay(day, range?.end);
                      const selected = isRange ? isStart || isEnd : isSameDay(day, single);
                      const inSpan = !!span && isDayBetween(day, span[0], span[1]);
                      const band = !inSpan
                        ? undefined
                        : isSameDay(day, span?.[0])
                          ? 'start'
                          : isSameDay(day, span?.[1])
                            ? 'end'
                            : 'middle';
                      return (
                        <td
                          key={iso}
                          aria-selected={selected || (inSpan && !previewing) || undefined}
                          data-band={band}
                          data-preview={(band && previewing) || undefined}
                          data-first={day.getDate() === 1 || undefined}
                          data-last={isSameDay(day, endOfMonth(day)) || undefined}
                          className={styles.cell}
                        >
                          <button
                            type="button"
                            data-day={iso}
                            data-outside={outside || undefined}
                            data-selected={selected || undefined}
                            data-hover-end={(previewing && band && isSameDay(day, hover)) || undefined}
                            tabIndex={!outside && isSameDay(day, tabDay) ? 0 : -1}
                            aria-label={dayName.format(day)}
                            aria-disabled={disabled || undefined}
                            aria-current={isSameDay(day, today) ? 'date' : undefined}
                            className={styles.day}
                            onClick={() => choose(startOfDay(day))}
                            onFocus={() => {
                              if (!isSameDay(day, focusDay)) setFocusDay(startOfDay(day));
                              if (previewing) setHover(startOfDay(day));
                            }}
                            onPointerEnter={() => {
                              if (previewing) setHover(startOfDay(day));
                            }}
                          >
                            {day.getDate()}
                          </button>
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        );
      })}
    </div>
  );
}
