import { type HTMLAttributes, type ReactNode } from 'react';

import { cx } from '../utils/cx';
import { type Tone } from '../utils/tone';
import styles from './Badge.module.css';

export interface BadgeProps extends HTMLAttributes<HTMLSpanElement> {
  tone?: Tone;
  variant?: 'soft' | 'outline' | 'solid';
  shape?: 'rounded' | 'pill';
  size?: 'md' | 'lg';
  /** A dot before the label; `pulse` for something live. */
  dot?: boolean;
  pulse?: boolean;
  icon?: ReactNode;
}

/** A state or a category, in a word. */
export function Badge({
  tone = 'neutral',
  variant = 'soft',
  shape = 'rounded',
  size = 'md',
  dot,
  pulse,
  icon,
  className,
  children,
  ...rest
}: BadgeProps) {
  return (
    <span
      {...rest}
      data-tone={tone}
      data-variant={variant}
      data-shape={shape}
      data-size={size}
      data-pulse={pulse || undefined}
      className={cx(styles.root, className)}
    >
      {dot || pulse ? <span className={styles.dot} aria-hidden /> : null}
      {icon}
      {children}
    </span>
  );
}
