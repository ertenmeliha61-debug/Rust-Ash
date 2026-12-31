import { Slot } from 'radix-ui';
import { type ButtonHTMLAttributes, type ReactNode, type Ref } from 'react';

import { cx } from '../utils/cx';
import styles from './Button.module.css';
import { Spinner } from './Spinner';

export type ButtonVariant =
  'primary' | 'accent' | 'secondary' | 'outline' | 'ghost' | 'danger' | 'destructive';
export type ButtonSize = 'sm' | 'md' | 'lg';

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  /** `pill` for the one or two actions a surface is about; `rounded` elsewhere. */
  shape?: 'rounded' | 'pill';
  /** An icon before the label. */
  icon?: ReactNode;
  /** After the label: a shortcut (`<Kbd>`), a chevron. */
  trailing?: ReactNode;
  /** Shows a spinner in place of the content, and disables the button. */
  loading?: boolean;
  /** Fills the width of its container. */
  block?: boolean;
  /** Renders the child element (a link, say) with the button's looks. */
  asChild?: boolean;
  ref?: Ref<HTMLButtonElement>;
}

export function Button({
  variant = 'secondary',
  size = 'md',
  shape = 'rounded',
  icon,
  trailing,
  loading = false,
  block = false,
  asChild = false,
  type = 'button',
  disabled,
  className,
  children,
  ...rest
}: ButtonProps) {
  const Comp = asChild ? Slot.Root : 'button';
  return (
    <Comp
      {...rest}
      {...(asChild ? {} : { type })}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      data-variant={variant}
      data-size={size}
      data-shape={shape}
      data-block={block}
      data-loading={loading}
      className={cx(styles.root, className)}
    >
      {asChild ? (
        children
      ) : (
        <>
          {icon ? <span className={styles.icon}>{icon}</span> : null}
          <span className={styles.label}>{children}</span>
          {trailing ? <span className={styles.trailing}>{trailing}</span> : null}
          {loading ? (
            <span className={styles.spinner}>
              <Spinner size={size === 'lg' ? 18 : 15} />
            </span>
          ) : null}
        </>
      )}
    </Comp>
  );
}
