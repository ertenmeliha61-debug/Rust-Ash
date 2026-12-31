import { Check, Copy } from 'lucide-react';
import { Tooltip as Primitive } from 'radix-ui';
import { type HTMLAttributes, type MouseEvent, type ReactNode, useState } from 'react';

import { cx } from '../utils/cx';
import { useCopy } from './CopyField';
import styles from './CopyText.module.css';
import { usePortalContainer } from './Portal';
import { Mono, VisuallyHidden } from './Text';

/**
 * middleTruncate keeps both ends of a long identifier and drops its middle:
 * `sha256:9f2c…41ab`. A text no longer than what would be kept stays whole.
 */
export function middleTruncate(text: string, head = 8, tail = 4): string {
  const start = Math.max(0, Math.floor(head));
  const end = Math.max(0, Math.floor(tail));
  if (text.length <= start + end + 1) return text;
  return `${text.slice(0, start)}…${end > 0 ? text.slice(-end) : ''}`;
}

export interface CopyTextProps extends Omit<HTMLAttributes<HTMLSpanElement>, 'children' | 'onCopy'> {
  /** What is shown: an identifier, a digest, an address, a command. */
  text: string;
  /** What is copied, where it differs from what is shown (the whole address behind a short name). */
  value?: string;
  /** Shown in place of `text` where it needs more than characters: a link, a `Highlight`. */
  children?: ReactNode;
  /** Set to false for words rather than identifiers. */
  mono?: boolean;
  /**
   * Keeps the text on one line. `end` cuts it where its room ends; `middle`
   * keeps `head` characters of its start and `tail` of its end. The whole
   * text is in the title. Without it, a long text wraps.
   */
  truncate?: 'end' | 'middle';
  /** With `truncate="middle"`: how many characters of the start stay (8). */
  head?: number;
  /** With `truncate="middle"`: how many characters of the end stay (4). */
  tail?: number;
  /** `chip`: on a small tile of its own, for an identifier among words. */
  variant?: 'plain' | 'chip';
  /** A click on the text copies too (the button stays, for the keyboard). */
  clickable?: boolean;
  /** When the copy button shows: under the pointer and on focus (default), or always. */
  reveal?: 'hover' | 'always';
  copyLabel?: string;
  /** Said for a moment after copying. */
  copiedLabel?: string;
  failedLabel?: string;
  onCopied?: (value: string) => void;
}

/**
 * A piece of text that can be copied where it stands: in a table cell, a
 * property, a sentence. The button appears under the pointer and on focus,
 * turns into a tick and says "Copied" for a moment. For a value in a field
 * of its own, see `CopyField`; for a button alone, `CopyButton`.
 */
export function CopyText({
  text,
  value,
  children,
  mono = true,
  truncate,
  head = 8,
  tail = 4,
  variant = 'plain',
  clickable = false,
  reveal = 'hover',
  copyLabel = 'Copy',
  copiedLabel = 'Copied',
  failedLabel = 'Could not copy',
  onCopied,
  className,
  ...rest
}: CopyTextProps) {
  const container = usePortalContainer();
  const { state, copy } = useCopy();
  const [pointed, setPointed] = useState(false);
  const said = state === 'copied' ? copiedLabel : state === 'failed' ? failedLabel : '';
  const shown = children ?? (truncate === 'middle' ? middleTruncate(text, head, tail) : text);

  const run = () => {
    const what = value ?? text;
    void copy(what).then((ok) => {
      if (ok) onCopied?.(what);
    });
  };
  const onTextClick = (e: MouseEvent<HTMLSpanElement>) => {
    // a link inside keeps its click, and so does someone selecting a part of the text
    if (e.defaultPrevented || (e.target as Element).closest('a, button')) return;
    if (typeof window !== 'undefined' && window.getSelection()?.isCollapsed === false) return;
    run();
  };

  const textProps = {
    className: styles.text,
    title: truncate ? text : undefined,
    onClick: clickable ? onTextClick : undefined,
  };

  return (
    <span
      {...rest}
      data-variant={variant}
      data-truncate={truncate}
      data-reveal={reveal}
      data-state={state}
      data-clickable={clickable || undefined}
      className={cx(styles.root, className)}
    >
      {mono ? <Mono {...textProps}>{shown}</Mono> : <span {...textProps}>{shown}</span>}
      {/* the tooltip is held open while there is something to say */}
      <Primitive.Root open={pointed || state !== 'idle'} onOpenChange={setPointed}>
        <Primitive.Trigger asChild>
          <button type="button" className={styles.button} aria-label={said || copyLabel} onClick={run}>
            {state === 'copied' ? <Check className={styles.done} /> : <Copy />}
          </button>
        </Primitive.Trigger>
        <Primitive.Portal container={container}>
          <Primitive.Content
            className={styles.tip}
            data-copy={state}
            side="top"
            sideOffset={6}
            collisionPadding={8}
          >
            {said || copyLabel}
          </Primitive.Content>
        </Primitive.Portal>
      </Primitive.Root>
      <VisuallyHidden role="status">{said}</VisuallyHidden>
    </span>
  );
}
