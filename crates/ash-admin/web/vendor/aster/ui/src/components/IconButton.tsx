import { type ButtonHTMLAttributes, type ReactNode, type Ref } from 'react';

import { cx } from '../utils/cx';
import styles from './IconButton.module.css';
import { Tooltip } from './Tooltip';

export interface IconButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'children'> {
  /** What the button does: its accessible name, and its tooltip. */
  label: string;
  icon: ReactNode;
  variant?: 'ghost' | 'secondary' | 'outline';
  size?: 'sm' | 'md' | 'lg';
  shape?: 'rounded' | 'round';
  /** Pressed, as a toggle shows it. */
  active?: boolean;
  /** Set to false where the label is visible next to the button anyway. */
  tooltip?: boolean;
  ref?: Ref<HTMLButtonElement>;
}

export function IconButton({
  label,
  icon,
  variant = 'ghost',
  size = 'md',
  shape = 'rounded',
  active,
  tooltip = true,
  type = 'button',
  className,
  ...rest
}: IconButtonProps) {
  const button = (
    <button
      {...rest}
      type={type}
      aria-label={label}
      aria-pressed={active}
      data-variant={variant}
      data-size={size}
      data-shape={shape}
      data-active={active || undefined}
      className={cx(styles.root, className)}
    >
      {icon}
    </button>
  );
  return tooltip ? <Tooltip content={label}>{button}</Tooltip> : button;
}
