import { Check, ChevronRight } from 'lucide-react';
import { DropdownMenu as Primitive, Popover as PopoverPrimitive } from 'radix-ui';
import { createContext, type ReactElement, type ReactNode, type SyntheticEvent, use, useId } from 'react';

import { cx } from '../utils/cx';
import styles from './Menu.module.css';
import { usePortalContainer } from './Portal';

/** The size of the menu, from the menu to the sub-menus it opens. */
const SizeContext = createContext<'sm' | 'md'>('md');

export interface MenuProps {
  /** The button that opens the menu. */
  trigger: ReactElement;
  align?: 'start' | 'center' | 'end';
  side?: 'top' | 'right' | 'bottom' | 'left';
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  /** `sm`: shorter items in smaller type, for a menu opened from a small control in a dense row. */
  size?: 'sm' | 'md';
  /** The trigger opens nothing. By default, whether the trigger itself is `disabled`. */
  disabled?: boolean;
  /**
   * Clicks and keys in the menu stop at the menu. Events travel from a menu
   * to what holds its trigger, although the menu floats elsewhere: set this
   * where the trigger sits in something that itself answers to them (a row
   * that opens when clicked).
   */
  contained?: boolean;
  children: ReactNode;
  className?: string;
}

function stop(e: SyntheticEvent) {
  e.stopPropagation();
}

/** A short list of things to do with what the trigger stands for. */
export function Menu({
  trigger,
  align = 'start',
  side = 'bottom',
  open,
  onOpenChange,
  size = 'md',
  disabled,
  contained = false,
  children,
  className,
}: MenuProps) {
  const container = usePortalContainer();
  // A disabled button still hears the pointer go down on it, which is what
  // opens a menu: the trigger has to be told that it is off.
  const off = disabled ?? (trigger.props as { disabled?: boolean }).disabled === true;
  return (
    // Not modal: a modal menu locks scrolling by adding a <style> element,
    // which the console's Content-Security-Policy refuses.
    <Primitive.Root open={open} onOpenChange={onOpenChange} modal={false}>
      <Primitive.Trigger asChild disabled={off || undefined}>
        {trigger}
      </Primitive.Trigger>
      <Primitive.Portal container={container}>
        <Primitive.Content
          className={cx(styles.content, className)}
          data-size={size === 'sm' ? size : undefined}
          align={align}
          side={side}
          sideOffset={6}
          collisionPadding={8}
          onClick={contained ? stop : undefined}
          onKeyDown={contained ? stop : undefined}
        >
          <SizeContext value={size}>{children}</SizeContext>
        </Primitive.Content>
      </Primitive.Portal>
    </Primitive.Root>
  );
}

export interface MenuItemProps {
  icon?: ReactNode;
  /** At the far end: a shortcut, a count. */
  trailing?: ReactNode;
  tone?: 'default' | 'accent' | 'danger';
  disabled?: boolean;
  /**
   * Why the item is disabled, on a second line under its label. An item
   * that says why stays reachable with the arrow keys (so the reason is
   * read out too); choosing it does nothing.
   */
  disabledReason?: ReactNode;
  /** The menu stays open after the item is chosen (a setting among several). */
  keepOpen?: boolean;
  onSelect?: () => void;
  children: ReactNode;
}

export function MenuItem({
  icon,
  trailing,
  tone = 'default',
  disabled,
  disabledReason,
  keepOpen,
  onSelect,
  children,
}: MenuItemProps) {
  const labelId = useId();
  const reasonId = useId();
  if (disabled && hasContent(disabledReason)) {
    return (
      <Primitive.Item
        className={styles.item}
        data-tone={tone}
        data-disabled=""
        data-explained=""
        aria-disabled="true"
        aria-labelledby={labelId}
        aria-describedby={reasonId}
        onSelect={(e) => e.preventDefault()}
      >
        {icon}
        <span className={styles.itemText}>
          <span id={labelId} className={styles.itemLabel}>
            {children}
          </span>
          <span id={reasonId} className={styles.itemReason}>
            {disabledReason}
          </span>
        </span>
        {trailing ? <span className={styles.itemTrailing}>{trailing}</span> : null}
      </Primitive.Item>
    );
  }
  return (
    <Primitive.Item
      className={styles.item}
      data-tone={tone}
      disabled={disabled}
      onSelect={
        keepOpen
          ? (e) => {
              e.preventDefault();
              onSelect?.();
            }
          : onSelect
      }
    >
      {icon}
      <span className={styles.itemLabel}>{children}</span>
      {trailing ? <span className={styles.itemTrailing}>{trailing}</span> : null}
    </Primitive.Item>
  );
}

function hasContent(node: ReactNode): boolean {
  return node !== undefined && node !== null && node !== false && node !== '';
}

/** One of several, the current one ticked. */
export function MenuChoice({
  checked,
  onSelect,
  icon,
  children,
}: {
  checked: boolean;
  onSelect: () => void;
  icon?: ReactNode;
  children: ReactNode;
}) {
  return (
    <Primitive.Item className={styles.item} onSelect={onSelect} role="menuitemradio" aria-checked={checked}>
      {icon}
      <span className={styles.itemLabel}>{children}</span>
      <span className={styles.itemTrailing}>{checked ? <Check /> : null}</span>
    </Primitive.Item>
  );
}

export interface MenuCheckProps {
  checked: boolean;
  onCheckedChange?: (checked: boolean) => void;
  icon?: ReactNode;
  disabled?: boolean;
  /** The menu stays open after the item is chosen (a setting among several). */
  keepOpen?: boolean;
  children: ReactNode;
}

/** Something that is on or off, ticked while it is on. */
export function MenuCheck({ checked, onCheckedChange, icon, disabled, keepOpen, children }: MenuCheckProps) {
  return (
    <Primitive.CheckboxItem
      className={styles.item}
      checked={checked}
      onCheckedChange={onCheckedChange}
      disabled={disabled}
      onSelect={keepOpen ? (e) => e.preventDefault() : undefined}
    >
      {icon}
      <span className={styles.itemLabel}>{children}</span>
      <span className={styles.itemTrailing}>{checked ? <Check /> : null}</span>
    </Primitive.CheckboxItem>
  );
}

export interface MenuSubProps {
  /** The item that opens the sub-menu. */
  label: ReactNode;
  icon?: ReactNode;
  disabled?: boolean;
  /** The sub-menu's items. */
  children: ReactNode;
}

/** An item that opens more items beside it (on hover, ArrowRight or Enter). */
export function MenuSub({ label, icon, disabled, children }: MenuSubProps) {
  const container = usePortalContainer();
  const size = use(SizeContext);
  return (
    <Primitive.Sub>
      <Primitive.SubTrigger className={styles.item} disabled={disabled}>
        {icon}
        <span className={styles.itemLabel}>{label}</span>
        <span className={styles.itemTrailing}>
          <ChevronRight />
        </span>
      </Primitive.SubTrigger>
      <Primitive.Portal container={container}>
        {/* over the parent's edge a little, its first item level with the trigger */}
        <Primitive.SubContent
          className={styles.content}
          data-size={size === 'sm' ? size : undefined}
          sideOffset={-2}
          alignOffset={-5}
          collisionPadding={8}
        >
          {children}
        </Primitive.SubContent>
      </Primitive.Portal>
    </Primitive.Sub>
  );
}

export function MenuSeparator() {
  return <Primitive.Separator className={styles.separator} />;
}

export function MenuLabel({ children }: { children: ReactNode }) {
  return <Primitive.Label className={styles.label}>{children}</Primitive.Label>;
}

export interface PopoverProps {
  trigger: ReactElement;
  align?: 'start' | 'center' | 'end';
  side?: 'top' | 'right' | 'bottom' | 'left';
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  children: ReactNode;
  className?: string;
}

/** A small surface anchored to its trigger, for more than a menu holds. */
export function Popover({
  trigger,
  align = 'center',
  side = 'bottom',
  open,
  onOpenChange,
  children,
  className,
}: PopoverProps) {
  const container = usePortalContainer();
  return (
    <PopoverPrimitive.Root open={open} onOpenChange={onOpenChange}>
      <PopoverPrimitive.Trigger asChild>{trigger}</PopoverPrimitive.Trigger>
      <PopoverPrimitive.Portal container={container}>
        <PopoverPrimitive.Content
          className={cx(styles.popover, className)}
          align={align}
          side={side}
          sideOffset={8}
          collisionPadding={8}
        >
          {children}
        </PopoverPrimitive.Content>
      </PopoverPrimitive.Portal>
    </PopoverPrimitive.Root>
  );
}
