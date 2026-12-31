import { type CSSProperties, type HTMLAttributes, type ReactNode } from 'react';

import { cx } from '../utils/cx';
import { type Hue, type Tone } from '../utils/tone';
import styles from './Progress.module.css';

function ratio(value: number, max: number): number {
  if (!(max > 0) || !Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value / max));
}

export interface ProgressProps extends Omit<HTMLAttributes<HTMLSpanElement>, 'children'> {
  /** How far; leave out while the amount is not known. */
  value?: number;
  max?: number;
  tone?: Tone;
  size?: 'sm' | 'md' | 'lg';
  /** How the part still to do is drawn. */
  rest?: 'plain' | 'hatched';
  /** What is progressing, for screen readers. */
  label?: string;
}

/** How far along something is. */
export function Progress({
  value,
  max = 100,
  tone = 'accent',
  size = 'md',
  rest = 'plain',
  label,
  className,
  ...props
}: ProgressProps) {
  const known = value !== undefined;
  return (
    <span
      {...props}
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={max}
      aria-valuenow={known ? value : undefined}
      data-tone={tone}
      data-size={size}
      data-rest={rest}
      data-indeterminate={!known || undefined}
      className={cx(styles.root, className)}
    >
      <span
        className={styles.fill}
        style={{ '--p': known ? ratio(value, max) : undefined } as CSSProperties}
      />
    </span>
  );
}

export interface SegmentMeterProps {
  value: number;
  max?: number;
  /** How many cells the whole is cut into. */
  cells?: number;
  tone?: Tone;
  size?: 'md' | 'lg';
  label?: string;
  className?: string;
}

/** A share, as lit cells: read at a glance, exact enough for a table. */
export function SegmentMeter({
  value,
  max = 100,
  cells = 10,
  tone,
  size = 'md',
  label,
  className,
}: SegmentMeterProps) {
  const lit = Math.round(ratio(value, max) * cells);
  return (
    <span
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={max}
      aria-valuenow={value}
      data-tone={tone}
      data-size={size}
      className={cx(styles.cells, className)}
    >
      {Array.from({ length: cells }, (_, i) => (
        <span
          key={i}
          className={styles.cell}
          style={{ '--i': i } as CSSProperties}
          data-on={i < lit || undefined}
        />
      ))}
    </span>
  );
}

export interface StackSegment {
  key: string;
  value: number;
  hue: Hue;
  label?: ReactNode;
  /** `hatched`: expected, not yet there. `outline`: room left. */
  pattern?: 'solid' | 'hatched' | 'outline';
  title?: string;
}

/** Parts of a whole, side by side in proportion. */
export function StackedBar({
  segments,
  size = 'md',
  label,
  className,
}: {
  segments: readonly StackSegment[];
  size?: 'md' | 'lg';
  label?: string;
  className?: string;
}) {
  const shown = segments.filter((s) => s.value > 0);
  return (
    <div role="img" aria-label={label} data-size={size} className={cx(styles.stack, className)}>
      {shown.map((s, i) => (
        <span
          key={s.key}
          title={s.title}
          data-hue={s.hue}
          data-pattern={s.pattern ?? 'solid'}
          data-first={i === 0 || undefined}
          data-last={i === shown.length - 1 || undefined}
          className={styles.segment}
          style={{ '--v': s.value } as CSSProperties}
        />
      ))}
    </div>
  );
}

export interface LegendItem {
  key: string;
  label: ReactNode;
  hue: Hue;
  value?: ReactNode;
  pattern?: 'solid' | 'hatched' | 'outline';
}

/** What the colours of a chart stand for; in `rows`, with each one's value. */
export function Legend({
  items,
  layout = 'inline',
  className,
}: {
  items: readonly LegendItem[];
  layout?: 'inline' | 'rows';
  className?: string;
}) {
  return (
    <ul data-layout={layout} className={cx(styles.legend, 'legend', className)}>
      {items.map((it) => (
        <li key={it.key} className={styles.legendItem}>
          <span className={styles.legendKey}>
            <span
              className={styles.swatch}
              data-hue={it.hue}
              data-pattern={it.pattern ?? 'solid'}
              aria-hidden
            />
            <span>{it.label}</span>
          </span>{' '}
          {it.value !== undefined ? <span className={styles.legendValue}>{it.value}</span> : null}
        </li>
      ))}
    </ul>
  );
}
