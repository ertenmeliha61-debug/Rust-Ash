import { Check, Minus } from 'lucide-react';
import { type InputHTMLAttributes, type ReactNode, type Ref, useEffect, useRef } from 'react';

import { cx } from '../utils/cx';
import styles from './Toggle.module.css';

type NativeProps = Omit<InputHTMLAttributes<HTMLInputElement>, 'type' | 'size'>;

interface Labelled {
  /** Beside the control; without it, give an `aria-label`. */
  label?: ReactNode;
  /** A second line under the label. */
  description?: ReactNode;
  className?: string;
}

function Row({
  label,
  description,
  disabled,
  className,
  children,
}: Labelled & { disabled?: boolean; children: ReactNode }) {
  if (label === undefined && description === undefined) return children;
  return (
    <label data-disabled={disabled || undefined} className={cx(styles.row, 'check', className)}>
      {children}
      <span className={styles.text}>
        {label !== undefined ? <span>{label}</span> : null}
        {description !== undefined ? <span className={styles.description}>{description}</span> : null}
      </span>
    </label>
  );
}

export interface CheckboxProps extends NativeProps, Labelled {
  /** Neither on nor off: some of what it stands for is selected. */
  indeterminate?: boolean;
  ref?: Ref<HTMLInputElement>;
}

export function Checkbox({
  label,
  description,
  indeterminate = false,
  className,
  ref,
  ...rest
}: CheckboxProps) {
  const own = useRef<HTMLInputElement | null>(null);
  useEffect(() => {
    if (own.current) own.current.indeterminate = indeterminate;
  }, [indeterminate]);
  return (
    <Row label={label} description={description} disabled={rest.disabled} className={className}>
      <span className={styles.box} data-kind="checkbox">
        <input
          {...rest}
          type="checkbox"
          className={styles.native}
          ref={(el) => {
            own.current = el;
            if (typeof ref === 'function') ref(el);
            else if (ref) ref.current = el;
          }}
        />
        <span className={styles.figure} aria-hidden>
          <Check className={styles.tick} />
          <Minus className={styles.dash} />
        </span>
      </span>
    </Row>
  );
}

export interface RadioProps extends NativeProps, Labelled {
  ref?: Ref<HTMLInputElement>;
}

export function Radio({ label, description, className, ...rest }: RadioProps) {
  return (
    <Row label={label} description={description} disabled={rest.disabled} className={className}>
      <span className={styles.box} data-kind="radio">
        <input {...rest} type="radio" className={styles.native} />
        <span className={styles.figure} aria-hidden />
      </span>
    </Row>
  );
}

export interface SwitchProps extends NativeProps, Labelled {
  size?: 'sm' | 'md';
  tone?: 'blue' | 'accent';
  ref?: Ref<HTMLInputElement>;
}

/** On or off, at once: a setting, not a choice to be submitted. */
export function Switch({ label, description, size = 'md', tone = 'blue', className, ...rest }: SwitchProps) {
  return (
    <Row label={label} description={description} disabled={rest.disabled} className={className}>
      <span className={styles.track} data-size={size} data-tone={tone}>
        <input {...rest} type="checkbox" role="switch" className={styles.native} />
        <span className={styles.rail} aria-hidden>
          <span className={styles.knob} />
        </span>
      </span>
    </Row>
  );
}
