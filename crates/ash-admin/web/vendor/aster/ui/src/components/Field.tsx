import { createContext, type ReactNode, use, useId } from 'react';

import { cx } from '../utils/cx';
import styles from './Field.module.css';

interface FieldContextValue {
  id: string;
  /** The label's own id: for controls that are not one native input (a
   * slider's thumbs, a group of cards), named with `aria-labelledby`. */
  labelId: string;
  describedBy?: string;
  invalid: boolean;
  required: boolean;
}

const FieldContext = createContext<FieldContextValue | null>(null);

/** What a control inside a `<Field>` takes from it: its id, its description, its state. */
export function useField(): Partial<FieldContextValue> {
  return use(FieldContext) ?? {};
}

/**
 * Cuts what is inside off from the `<Field>` around it: the controls take no
 * id, description or state from the field. For a control made of several (a
 * repeater's rows, the unit beside a number), where only one of them may
 * answer to the field's label: that one is given the field's `id` by hand.
 */
export function FieldScope({ children }: { children: ReactNode }) {
  return <FieldContext value={null}>{children}</FieldContext>;
}

export interface FieldProps {
  label: ReactNode;
  /** The control's id, when something outside must point at it (an error summary's link); one is made otherwise. */
  id?: string;
  /** Help under the control. */
  hint?: ReactNode;
  /** What is wrong; replaces the hint and marks the control invalid. */
  error?: ReactNode;
  required?: boolean;
  /** Says "optional" after the label. */
  optional?: ReactNode;
  layout?: 'stacked' | 'inline';
  className?: string;
  children: ReactNode;
}

/** A control with its label, its help and its error, tied together for assistive technology. */
export function Field({
  label,
  id: idProp,
  hint,
  error,
  required = false,
  optional,
  layout = 'stacked',
  className,
  children,
}: FieldProps) {
  const made = useId();
  const id = idProp ?? made;
  const labelId = `${id}-label`;
  const noteId = `${id}-note`;
  const note = error ?? hint;
  return (
    <FieldContext value={{ id, labelId, describedBy: note ? noteId : undefined, invalid: !!error, required }}>
      <div data-layout={layout} className={cx(styles.root, 'field', className)}>
        <label id={labelId} htmlFor={id} className={styles.label}>
          {label}
          {required ? (
            <span className={styles.required} aria-hidden>
              *
            </span>
          ) : null}
          {optional ? <span className={styles.optional}>{optional}</span> : null}
        </label>
        {children}
        {note ? (
          <span id={noteId} className={error ? styles.error : styles.hint} role={error ? 'alert' : undefined}>
            {note}
          </span>
        ) : null}
      </div>
    </FieldContext>
  );
}
