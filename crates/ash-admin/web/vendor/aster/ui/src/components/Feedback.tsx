import { CircleAlert, CircleCheck, Info, TriangleAlert } from 'lucide-react';
import { type CSSProperties, type HTMLAttributes, type ReactNode } from 'react';

import { cx } from '../utils/cx';
import { type Tone } from '../utils/tone';
import styles from './Feedback.module.css';
import { Spinner } from './Spinner';

export interface SkeletonProps {
  /** As wide as what holds it by default; a circle is as wide as it is high. */
  width?: number | string;
  height?: number | string;
  radius?: number | string;
  /** `circle`: an avatar, a glyph. `pill`: a badge, a button. `rect` (the default): text, a block. */
  shape?: 'rect' | 'circle' | 'pill';
  /** Without the shimmer: for many at once, or what stands in for something that will not come. */
  still?: boolean;
  className?: string;
}

/** The shape of something still on its way. */
export function Skeleton({ width, height = 14, radius, shape, still, className }: SkeletonProps) {
  return (
    <span
      aria-hidden
      data-shape={shape}
      data-still={still || undefined}
      className={cx(styles.skeleton, className)}
      style={
        {
          width: width ?? (shape === 'circle' ? height : '100%'),
          height,
          borderRadius: radius,
        } as CSSProperties
      }
    />
  );
}

export interface EmptyStateProps {
  icon?: ReactNode;
  title: ReactNode;
  children?: ReactNode;
  /** What to do about it. */
  actions?: ReactNode;
  size?: 'sm' | 'md';
  className?: string;
}

/** Nothing here, said plainly, with the way on. */
export function EmptyState({ icon, title, children, actions, size = 'md', className }: EmptyStateProps) {
  return (
    <div data-size={size} className={cx(styles.empty, className)}>
      {icon ? (
        <span className={styles.emptyIcon} aria-hidden>
          {icon}
        </span>
      ) : null}
      <div className={styles.emptyTitle}>{title}</div>
      {children ? <div className={styles.emptyText}>{children}</div> : null}
      {actions ? <div className={styles.emptyActions}>{actions}</div> : null}
    </div>
  );
}

const ICONS: Partial<Record<Tone, ReactNode>> = {
  ok: <CircleCheck />,
  warn: <TriangleAlert />,
  bad: <CircleAlert />,
  info: <Info />,
  neutral: <Info />,
};

export interface CalloutProps extends Omit<HTMLAttributes<HTMLDivElement>, 'title'> {
  tone?: Tone;
  title?: ReactNode;
  icon?: ReactNode;
}

/** Something the reader should know before going on. `tone="bad"` is an error. */
export function Callout({ tone = 'neutral', title, icon, className, children, ...rest }: CalloutProps) {
  return (
    <div
      role={tone === 'bad' ? 'alert' : 'note'}
      {...rest}
      data-tone={tone}
      className={cx(styles.callout, className)}
    >
      <span className={styles.calloutIcon} aria-hidden>
        {icon ?? ICONS[tone] ?? <Info />}
      </span>
      <div className={styles.calloutBody}>
        {title ? <div className={styles.calloutTitle}>{title}</div> : null}
        {children ? <div>{children}</div> : null}
      </div>
    </div>
  );
}

/** A whole region waiting for its first data. */
export function Loading({ label, className }: { label: string; className?: string }) {
  return (
    <div aria-busy className={cx(styles.loading, 'loading', className)}>
      <Spinner size={15} />
      {label}
    </div>
  );
}
