import { Eye, EyeOff } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';

import { useField } from './Field';
import { Input, type InputProps } from './Input';
import styles from './PasswordInput.module.css';

export interface PasswordInputProps extends Omit<InputProps, 'type'> {
  /** Shown in clear (controlled); leave out to let the toggle keep it. */
  visible?: boolean;
  defaultVisible?: boolean;
  onVisibleChange?: (visible: boolean) => void;
  /** The toggle's name while the text is hidden. */
  showLabel?: string;
  /** The toggle's name while the text is shown. */
  hideLabel?: string;
  /** More after the text, before the toggle: a strength, a generate button. */
  trailing?: ReactNode;
}

/**
 * A secret being typed: an input in the library's look, its text hidden
 * until the eye at its end shows it (and hides it again).
 */
export function PasswordInput({
  visible,
  defaultVisible = false,
  onVisibleChange,
  showLabel = 'Show password',
  hideLabel = 'Hide password',
  trailing,
  disabled,
  id,
  autoComplete = 'new-password',
  ...rest
}: PasswordInputProps) {
  const field = useField();
  const own = useId();
  const inputId = id ?? field.id ?? own;
  const [open, setOpen] = useState(defaultVisible);
  const shown = visible ?? open;
  return (
    <Input
      {...rest}
      id={inputId}
      disabled={disabled}
      type={shown ? 'text' : 'password'}
      autoComplete={autoComplete}
      autoCapitalize="off"
      data-visible={shown || undefined}
      trailing={
        <>
          {trailing}
          <button
            type="button"
            className={styles.toggle}
            aria-label={shown ? hideLabel : showLabel}
            aria-controls={inputId}
            title={shown ? hideLabel : showLabel}
            disabled={disabled}
            // the caret stays in the field
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => {
              setOpen(!shown);
              onVisibleChange?.(!shown);
            }}
          >
            {shown ? <EyeOff /> : <Eye />}
          </button>
        </>
      }
    />
  );
}
