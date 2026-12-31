import { Command } from 'cmdk';
import { Check, ChevronDown, ChevronRight } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';
import { type KeyboardEvent, type ReactNode, useLayoutEffect, useRef } from 'react';
import { Link } from 'react-router';

import { IconButton } from './common';
import { Menu } from './fields';
import './navigation.css';

interface Heading {
  title: string;
  sticky?: 'edge';
  breadcrumbs?: ReactNode;
  badge?: ReactNode;
  actions?: ReactNode;
}

export function PageHeader({ title, sticky, breadcrumbs, badge, actions }: Heading) {
  return (
    <header className="ash-page-header" data-sticky={sticky}>
      <div className="ash-page-bar">
        <div className="ash-page-heading">
          {breadcrumbs}
          <div className="ash-page-title">
            <h1 title={title}>{title}</h1>
            {badge}
          </div>
        </div>
        {actions && <div className="ash-page-actions">{actions}</div>}
      </div>
    </header>
  );
}

interface Crumb {
  label: ReactNode;
  to?: string;
  menu?: { to: string; label: string; current?: boolean }[];
  menuLabel?: string;
}

export function Breadcrumbs({
  items,
  renderLink,
}: {
  items: Crumb[];
  renderLink: (to: string, label: ReactNode) => ReactNode;
}) {
  return (
    <nav className="ash-breadcrumbs">
      <ol>
        {items.map(({ label, to, menu, menuLabel }, index) => (
          <li key={to ?? index}>
            {index > 0 && <ChevronRight size={15} aria-hidden />}
            <span aria-current={to === undefined ? 'page' : undefined}>
              {to === undefined ? label : renderLink(to, label)}
            </span>
            {menu && menu.length > 0 && menuLabel && (
              <Menu trigger={<IconButton icon={<ChevronDown />} size="sm" label={menuLabel} />}>
                {menu.map((item) => (
                  <DropdownMenu.Item key={item.to} asChild>
                    <Link className="ash-crumb-link" to={item.to} aria-current={item.current ? 'page' : undefined}>
                      {item.label}
                      {item.current && <Check aria-hidden />}
                    </Link>
                  </DropdownMenu.Item>
                ))}
              </Menu>
            )}
          </li>
        ))}
      </ol>
    </nav>
  );
}

interface TabList {
  label: string;
  value: string;
  items: { value: string; label: string; count?: number }[];
  onChange: (value: string) => void;
  size?: 'sm';
  variant?: 'pills';
}

export function Tabs({ label, value, items, onChange, size, variant }: TabList) {
  const selected = useRef<HTMLButtonElement>(null);
  const current = items.findIndex((item) => item.value === value);
  useLayoutEffect(() => {
    // Restore a tab reached through history without scrolling the page vertically.
    const tab = selected.current;
    const row = tab?.parentElement;
    if (!tab || !row) return;
    const bounds = row.getBoundingClientRect();
    const item = tab.getBoundingClientRect();
    if (item.left < bounds.left) row.scrollLeft += item.left - bounds.left;
    else if (item.right > bounds.right) row.scrollLeft += item.right - bounds.right;
  }, [value, current]);

  function move(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const last = items.length - 1;
    let next: number;
    switch (event.key) {
      case 'ArrowLeft':
        next = index === 0 ? last : index - 1;
        break;
      case 'ArrowRight':
        next = index === last ? 0 : index + 1;
        break;
      case 'Home':
        next = 0;
        break;
      case 'End':
        next = last;
        break;
      default:
        return;
    }
    event.preventDefault();
    event.currentTarget.parentElement?.querySelectorAll('button')[next]?.focus();
    if (next !== current) onChange(items[next]!.value);
  }

  return (
    <div className="ash-tabs" role="tablist" aria-label={label} data-size={size} data-variant={variant}>
      {items.map((item, index) => (
        <button
          type="button"
          key={item.value}
          role="tab"
          ref={index === current ? selected : undefined}
          aria-selected={index === current}
          tabIndex={index === Math.max(0, current) ? 0 : -1}
          onClick={() => {
            if (index !== current) onChange(item.value);
          }}
          onKeyDown={(event) => move(event, index)}
        >
          {item.label}
          {item.count !== undefined && <span>{item.count}</span>}
        </button>
      ))}
    </div>
  );
}

export function CommandGroup({
  heading,
  value,
  children,
}: {
  heading?: ReactNode;
  value?: string;
  children: ReactNode;
}) {
  return (
    <Command.Group className="ash-command-group" heading={heading} value={value}>
      {children}
    </Command.Group>
  );
}

interface Item {
  value: string;
  title: string;
  icon?: ReactNode;
  meta?: ReactNode;
  keywords?: string[];
  onSelect: (value: string) => void;
}

export function CommandItem({ title, icon, meta, value, keywords = [], onSelect }: Item) {
  // The stable value is a route identifier. Search by the localized label as well.
  const terms = [title, ...keywords];
  if (typeof meta === 'string') terms.push(meta);
  return (
    <Command.Item className="ash-command-item" value={value} keywords={terms} onSelect={onSelect}>
      {icon && (
        <span className="ash-command-icon" aria-hidden>
          {icon}
        </span>
      )}
      <span className="ash-command-title">{title}</span>
      {meta && <span className="ash-command-meta">{meta}</span>}
    </Command.Item>
  );
}
