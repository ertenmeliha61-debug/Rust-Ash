import { Tooltip as Primitive } from 'radix-ui';
import { type ReactElement, type ReactNode, useState } from 'react';

import { usePortalContainer } from './Portal';
import styles from './Tooltip.module.css';

export const TooltipProvider = Primitive.Provider;

export interface TooltipProps {
  content: ReactNode;
  /** A shortcut shown after the text, as `<Kbd>` elements. */
  keys?: ReactNode;
  side?: 'top' | 'right' | 'bottom' | 'left';
  align?: 'start' | 'center' | 'end';
  /** Never shows, but stays in place: for a tooltip wanted only at times (a
   * collapsed sidebar's labels), without the element being rebuilt. */
  disabled?: boolean;
  /** The element the tooltip describes; it must take a ref. */
  children: ReactElement;
}

export function Tooltip({
  content,
  keys,
  side = 'top',
  align = 'center',
  disabled = false,
  children,
}: TooltipProps) {
  const container = usePortalContainer();
  const [open, setOpen] = useState(false);
  if (content === null || content === undefined || content === '') return children;
  return (
    <Primitive.Root open={open && !disabled} onOpenChange={setOpen}>
      <Primitive.Trigger asChild>{children}</Primitive.Trigger>
      <Primitive.Portal container={container}>
        <Primitive.Content
          className={styles.content}
          side={side}
          align={align}
          sideOffset={6}
          collisionPadding={8}
        >
          {content}
          {keys ? <span className={styles.keys}>{keys}</span> : null}
        </Primitive.Content>
      </Primitive.Portal>
    </Primitive.Root>
  );
}
