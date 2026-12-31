import { type HTMLAttributes } from 'react';

import { cx } from '../utils/cx';
import styles from './Text.module.css';

type SpanProps = HTMLAttributes<HTMLSpanElement>;

/** An identifier, a path, an address: text that is read character by character. */
export function Mono({ className, ...rest }: SpanProps) {
  return <span {...rest} className={cx(styles.mono, 'mono', className)} />;
}

/** A number, in figures that line up in a column. */
export function Num({ className, ...rest }: SpanProps) {
  return <span {...rest} className={cx(styles.num, className)} />;
}

/** Secondary text. */
export function Muted({ className, faint, ...rest }: SpanProps & { faint?: boolean }) {
  return <span {...rest} className={cx(faint ? styles.faint : styles.muted, className)} />;
}

/** One line, cut with an ellipsis; the full text in the title. */
export function Truncate({ className, children, ...rest }: SpanProps) {
  return (
    <span
      title={typeof children === 'string' ? children : undefined}
      {...rest}
      className={cx(styles.truncate, className)}
    >
      {children}
    </span>
  );
}

export function InlineCode({ className, ...rest }: HTMLAttributes<HTMLElement>) {
  return <code {...rest} className={cx(styles.code, 'mono', className)} />;
}

export function Separator({
  orientation = 'horizontal',
  className,
}: {
  orientation?: 'horizontal' | 'vertical';
  className?: string;
}) {
  return (
    <hr
      data-orientation={orientation}
      aria-orientation={orientation}
      className={cx(styles.separator, className)}
    />
  );
}

/** Text for screen readers only. */
export function VisuallyHidden({ className, ...rest }: SpanProps) {
  return <span {...rest} className={cx(styles.srOnly, className)} />;
}
