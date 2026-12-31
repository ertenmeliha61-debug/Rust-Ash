import {
  type ChangeEvent,
  type ClipboardEvent,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  type Ref,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import { useField } from './Field';
import fieldStyles from './Input.module.css';
import { isComposing, PickerChip, useControllable } from './PickerParts';
import styles from './TagInput.module.css';

export interface TagInputProps {
  /** The tags. Leave undefined to let the field keep them (`defaultValue`). */
  value?: readonly string[];
  defaultValue?: readonly string[];
  onChange?: (tags: string[]) => void;
  /** In the field while it has no tags. */
  placeholder?: string;
  /**
   * What is wrong with a tag: a message (shown on the chip, said to screen
   * readers) or `false`; nothing, `true` or '' when it is fine. Invalid tags
   * are kept, marked; the owner decides what to do with them.
   */
  validate?: (tag: string) => string | boolean | null | undefined;
  /** What a typed tag becomes before it is added (trimmed by default; lower-case it, say). */
  transform?: (text: string) => string;
  /** Called with a tag that was refused because it is already there (that chip flashes). */
  onDuplicate?: (tag: string) => void;
  /** At most this many tags; more are refused. */
  max?: number;
  /** Backspace in the empty field takes the last tag back into the text to edit it, or removes it. */
  backspace?: 'edit' | 'remove';
  /** For identifiers (`env:prod`, `team=ops`): tags in mono. */
  mono?: boolean;
  /** Before the tags: an icon. */
  leading?: ReactNode;
  /** The accessible name of a tag's remove button. */
  removeLabel?: (tag: string) => string;
  /** Said by screen readers after an invalid tag whose `validate` gave no message. */
  invalidLabel?: string;
  size?: 'sm' | 'md' | 'lg';
  /** The name of the hidden inputs (one per tag) that carry the tags in a form. */
  name?: string;
  disabled?: boolean;
  invalid?: boolean;
  id?: string;
  'aria-label'?: string;
  className?: string;
  ref?: Ref<HTMLInputElement>;
}

/** The parts of pasted or typed text: a comma (also the full-width ， and 、 of CJK input) or a line ends a tag. */
const SEPARATORS = /[,，、\n\r]+/;

/** What `validate` said: a message, '' for "invalid" without one, or null when the tag is fine. */
function problemOf(result: string | boolean | null | undefined): string | null {
  if (result === false) return '';
  return typeof result === 'string' && result !== '' ? result : null;
}

/**
 * Free values, typed: each is committed with Enter or a comma (a pasted list
 * is split at commas and line breaks), shown as a chip with its remove
 * button. Duplicates are refused (the chip already there flashes), invalid
 * tags are marked, Backspace in the empty field edits or removes the last.
 */
export function TagInput({
  value,
  defaultValue,
  onChange,
  placeholder,
  validate,
  transform = (text) => text.trim(),
  onDuplicate,
  max,
  backspace = 'edit',
  mono = false,
  leading,
  removeLabel = (tag) => `Remove ${tag}`,
  invalidLabel = 'Invalid',
  size = 'md',
  name,
  disabled = false,
  invalid,
  id,
  'aria-label': ariaLabel,
  className,
  ref,
}: TagInputProps) {
  const field = useField();
  const [tags, setTags] = useControllable<readonly string[]>(value, defaultValue ?? []);
  const [text, setText] = useState('');
  const [flash, setFlash] = useState<{ tag: string; n: number } | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);

  const problems = tags.map((t) => (validate ? problemOf(validate(t)) : null));
  const bad = invalid ?? field.invalid ?? false;

  function change(next: string[]) {
    setTags(next);
    onChange?.(next);
  }

  /** Adds what it can of `parts`; returns whether anything was added or refused (the text is used up). */
  function add(parts: readonly string[]): boolean {
    const next = [...tags];
    let refused: string | null = null;
    let used = false;
    for (const part of parts) {
      const tag = transform(part);
      if (!tag) continue;
      used = true;
      if (next.includes(tag)) {
        refused = tag;
        continue;
      }
      if (max !== undefined && next.length >= max) break;
      next.push(tag);
    }
    if (next.length !== tags.length) change(next);
    if (refused !== null) {
      const tag = refused;
      setFlash((f) => ({ tag, n: (f?.n ?? 0) + 1 }));
      onDuplicate?.(tag);
    }
    return used;
  }

  function commitText(): boolean {
    if (!text.trim()) return false;
    add(text.split(SEPARATORS));
    setText('');
    return true;
  }

  function remove(index: number) {
    change(tags.filter((_, i) => i !== index));
    inputRef.current?.focus();
  }

  function onInput(e: ChangeEvent<HTMLInputElement>) {
    const next = e.target.value;
    if (!SEPARATORS.test(next)) {
      setText(next);
      return;
    }
    // a comma typed (or a list dropped in): what is before the last separator becomes tags
    const parts = next.split(SEPARATORS);
    const rest = parts.pop() ?? '';
    add(parts);
    setText(rest.trimStart());
  }

  function onPaste(e: ClipboardEvent<HTMLInputElement>) {
    const pasted = e.clipboardData.getData('text/plain');
    if (!SEPARATORS.test(pasted)) return; // one word: pasted as text, as usual
    e.preventDefault();
    const el = e.currentTarget;
    const from = el.selectionStart ?? text.length;
    const to = el.selectionEnd ?? text.length;
    add((text.slice(0, from) + pasted + text.slice(to)).split(SEPARATORS));
    setText('');
  }

  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (isComposing(e)) return;
    if (e.key === 'Enter') {
      if (commitText()) e.preventDefault(); // a tag, not a submitted form
      return;
    }
    if (e.key === 'Backspace' && text === '' && tags.length > 0) {
      const el = e.currentTarget;
      if (el.selectionStart !== 0 || el.selectionEnd !== 0) return;
      e.preventDefault();
      const last = tags[tags.length - 1] ?? '';
      change(tags.slice(0, -1));
      if (backspace === 'edit') setText(last);
      return;
    }
    if (e.key === 'Escape' && text !== '') {
      e.preventDefault();
      setText('');
    }
  }

  // a press anywhere in the field puts the caret in its text
  function onFieldMouseDown(e: MouseEvent<HTMLDivElement>) {
    if (disabled || e.target === inputRef.current) return;
    if (e.target instanceof Element && e.target.closest('button')) return;
    e.preventDefault();
    inputRef.current?.focus();
  }

  const full = max !== undefined && tags.length >= max;

  return (
    <div
      data-size={size}
      data-invalid={bad || undefined}
      data-disabled={disabled || undefined}
      data-empty={tags.length === 0 || undefined}
      className={cx(fieldStyles.wrap, styles.field, className)}
      onMouseDown={onFieldMouseDown}
    >
      {leading ? <span className={cx(fieldStyles.affix, styles.lead)}>{leading}</span> : null}
      {tags.map((tag, i) => {
        const problem = problems[i];
        return (
          <PickerChip
            key={tag}
            label={tag}
            mono={mono}
            invalid={problem != null}
            title={problem || tag}
            note={problem == null ? undefined : problem || invalidLabel}
            flash={flash?.tag === tag ? flash.n : undefined}
            removeLabel={removeLabel(tag)}
            onRemove={() => remove(i)}
            removeTabbable
            disabled={disabled}
            className={styles.chip}
          />
        );
      })}
      <input
        ref={(el) => {
          inputRef.current = el;
          if (typeof ref === 'function') ref(el);
          else if (ref) ref.current = el;
        }}
        id={id ?? field.id}
        type="text"
        aria-label={ariaLabel}
        aria-describedby={field.describedBy}
        aria-invalid={bad || undefined}
        aria-required={field.required || undefined}
        autoComplete="off"
        spellCheck={false}
        enterKeyHint="enter"
        disabled={disabled}
        readOnly={full && text === ''}
        placeholder={tags.length ? undefined : placeholder}
        value={text}
        onChange={onInput}
        onPaste={onPaste}
        onKeyDown={onKeyDown}
        onBlur={() => {
          commitText();
        }}
        data-mono={mono || undefined}
        className={cx(fieldStyles.input, styles.input)}
      />
      {name
        ? tags.map((t) => <input key={t} type="hidden" name={name} value={t} disabled={disabled} />)
        : null}
    </div>
  );
}
