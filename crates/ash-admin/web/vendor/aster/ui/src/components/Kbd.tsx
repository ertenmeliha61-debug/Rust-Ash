import { type HTMLAttributes } from 'react';

import { cx } from '../utils/cx';
import styles from './Kbd.module.css';

export interface KbdProps extends HTMLAttributes<HTMLElement> {
  size?: 'md' | 'lg';
  /** Without the key cap: a hint inside a field. */
  quiet?: boolean;
}

/** One key. A chord is several, side by side: `<Kbd>⌘</Kbd><Kbd>K</Kbd>`. */
export function Kbd({ size = 'md', quiet, className, ...rest }: KbdProps) {
  return (
    <kbd {...rest} data-size={size} data-quiet={quiet || undefined} className={cx(styles.root, className)} />
  );
}

/** The keys of one shortcut, e.g. `keys={['⌘', 'K']}`. */
export function Keys({
  keys,
  size,
  quiet,
}: {
  keys: readonly string[];
  size?: KbdProps['size'];
  quiet?: boolean;
}) {
  return (
    <span className={styles.group}>
      {keys.map((k) => (
        <Kbd key={k} size={size} quiet={quiet}>
          {k}
        </Kbd>
      ))}
    </span>
  );
}
