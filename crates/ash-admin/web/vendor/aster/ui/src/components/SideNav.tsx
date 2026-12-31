import { ChevronRight } from 'lucide-react';
import { Popover as PopoverPrimitive, Tooltip as TooltipPrimitive } from 'radix-ui';
import {
  isValidElement,
  type KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import { usePortalContainer } from './Portal';
import styles from './SideNav.module.css';
import tipStyles from './Tooltip.module.css';

/** The levels a SideNav shows: an entry, its children, theirs. Deeper ones are not shown. */
export const SIDENAV_DEPTH = 3;

export type SideNavTone = 'neutral' | 'ok' | 'warn' | 'bad' | 'info';

export interface SideNavItem {
  /** Unique in the whole navigation: `activeId` and the expanded list name items by it. */
  id: string;
  label: string;
  /** An icon (level 1), or a small glyph (levels 2 and 3). */
  icon?: ReactNode;
  /** Where the entry goes. Without it, the entry only opens and closes its children. */
  href?: string;
  /** A count or a short word at the end of the row. */
  badge?: string | number;
  badgeTone?: SideNavTone;
  /** What the badge means, for screen readers ("2 failing"). */
  badgeLabel?: string;
  /** Up to two more levels. */
  children?: readonly SideNavItem[];
  /** The full name on hover, where the label may be cut. */
  title?: string;
  /** More attributes for the entry's link, e.g. `{ 'data-nav': 'services' }`. */
  linkProps?: Readonly<Record<`data-${string}`, string | undefined>>;
}

export interface SideNavSection {
  id: string;
  /** A heading over the section's entries; none for the first, usually. */
  title?: string;
  /** Beside the heading: a small link or button. */
  action?: ReactNode;
  items: readonly SideNavItem[];
}

/** What `renderLink` is given: put it on the router's link (`<Link to={href} {...rest} />`). */
export interface SideNavLinkProps {
  href: string;
  className: string;
  children: ReactNode;
  'aria-current'?: 'page';
  'aria-describedby'?: string;
  title?: string;
  onClick?: () => void;
  [attribute: `data-${string}`]: string | undefined;
}

export interface SideNavProps {
  sections: readonly SideNavSection[];
  /** The entry of the page shown. Its branch opens, and it is marked. */
  activeId?: string;
  /** Renders a link (a router's); a plain `<a>` by default. */
  renderLink?: (link: SideNavLinkProps) => ReactNode;
  /**
   * The open entries (controlled), or the ones open at first. The branch of
   * the active entry opens by itself when the page changes (controlled: by
   * an `onExpandedChange` with it added).
   */
  expanded?: readonly string[];
  defaultExpanded?: readonly string[];
  onExpandedChange?: (ids: string[]) => void;
  /** A rail of icons: labels in tooltips, children in a panel beside it. */
  collapsed?: boolean;
  /** What the navigation is, for screen readers. */
  label: string;
  /** The names of the buttons that open and close an entry. */
  expandLabel?: (label: string) => string;
  collapseLabel?: (label: string) => string;
  className?: string;
}

interface Node {
  item: SideNavItem;
  level: number;
  parent?: string;
  /** Children within the depth shown. */
  kids: readonly SideNavItem[];
}

function index(sections: readonly SideNavSection[]): Map<string, Node> {
  const nodes = new Map<string, Node>();
  const walk = (items: readonly SideNavItem[], level: number, parent?: string) => {
    for (const item of items) {
      const kids = level < SIDENAV_DEPTH ? (item.children ?? []) : [];
      nodes.set(item.id, { item, level, parent, kids });
      walk(kids, level + 1, item.id);
    }
  };
  for (const s of sections) walk(s.items, 1);
  return nodes;
}

/** The ids from the top entry down to `id` (empty when it is not in the navigation). */
function pathTo(nodes: Map<string, Node>, id: string | undefined): string[] {
  const path: string[] = [];
  for (let at = id ? nodes.get(id) : undefined; at; at = at.parent ? nodes.get(at.parent) : undefined) {
    path.unshift(at.item.id);
  }
  return path;
}

const plainLink = ({ href, ...rest }: SideNavLinkProps) => <a href={href} {...rest} />;

/**
 * The navigation of an application, at its side: sections of entries up to
 * three levels deep, the page shown marked by a pill that slides from entry
 * to entry, the branches it is in opened. Collapsed, it is a rail of icons
 * whose children open in a panel beside it. Arrow keys move through the
 * entries (Right opens, Left closes or goes up).
 */
export function SideNav({
  sections,
  activeId,
  renderLink = plainLink,
  expanded,
  defaultExpanded,
  onExpandedChange,
  collapsed = false,
  label,
  expandLabel = (l) => `Show ${l}`,
  collapseLabel = (l) => `Hide ${l}`,
  className,
}: SideNavProps) {
  const nodes = useMemo(() => index(sections), [sections]);
  const activePath = useMemo(() => pathTo(nodes, activeId), [nodes, activeId]);

  // Open entries: the caller's, or our own; the branch of the active entry opens.
  // (the active entry opens too: its children are what one went there for)
  const [own, setOwn] = useState<readonly string[]>(() => [
    ...new Set([...(defaultExpanded ?? []), ...activePath]),
  ]);
  const [seenActive, setSeenActive] = useState(activeId);
  const controlled = expanded !== undefined;
  if (activeId !== seenActive) {
    setSeenActive(activeId);
    const missing = activePath.filter((id) => !own.includes(id));
    if (!controlled && missing.length) setOwn([...own, ...missing]);
  }
  const open = controlled ? expanded : own;
  useEffect(() => {
    if (!controlled) return;
    const missing = activePath.filter((id) => !expanded.includes(id));
    if (missing.length) onExpandedChange?.([...expanded, ...missing]);
    // only when the page changes: a branch closed by hand stays closed
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeId]);

  const isOpen = useCallback((id: string) => open.includes(id), [open]);
  const setOpen = useCallback(
    (id: string, on: boolean) => {
      const next = on ? [...new Set([...open, id])] : open.filter((x) => x !== id);
      if (!controlled) setOwn(next);
      onExpandedChange?.(next);
    },
    [open, controlled, onExpandedChange],
  );

  // The pill marks the deepest entry of the active path that can be seen.
  const pillId = useMemo(() => {
    if (collapsed) return activePath[0];
    let seen: string | undefined;
    for (const id of activePath) {
      seen = id;
      if (!isOpen(id)) break;
    }
    return seen;
  }, [activePath, collapsed, isOpen]);

  const root = useRef<HTMLElement>(null);
  const rows = useRef(new Map<string, HTMLElement>());
  const rowRef = useCallback(
    (id: string) => (el: HTMLElement | null) => {
      if (el) rows.current.set(id, el);
      else rows.current.delete(id);
    },
    [],
  );
  const openKey = open.join('|');
  // The pill slides when the entry it marks changes; while rows only move
  // (a branch above opening, the sidebar narrowing) it stays on its row.
  const marked = useRef<string | undefined>(undefined);
  const slideUntil = useRef(0);
  useLayoutEffect(() => {
    const nav = root.current;
    if (!nav) return;
    if (pillId !== marked.current) {
      marked.current = pillId;
      slideUntil.current = performance.now() + 420;
    }
    const place = () => {
      const row = pillId ? rows.current.get(pillId) : undefined;
      if (!row) {
        nav.dataset.empty = '';
        return;
      }
      delete nav.dataset.empty;
      if (performance.now() < slideUntil.current) nav.dataset.slide = '';
      else delete nav.dataset.slide;
      const r = row.getBoundingClientRect();
      const b = nav.getBoundingClientRect();
      // (the pill scrolls with the rows when the nav itself scrolls)
      nav.style.setProperty('--pill-x', `${r.left - b.left + nav.scrollLeft}px`);
      nav.style.setProperty('--pill-y', `${r.top - b.top + nav.scrollTop}px`);
      nav.style.setProperty('--pill-w', `${r.width}px`);
      nav.style.setProperty('--pill-h', `${r.height}px`);
    };
    place();
    let frame = 0;
    if (nav.dataset.ready !== 'true') {
      frame = requestAnimationFrame(() => {
        nav.dataset.ready = 'true';
      });
    }
    // Rows move when branches open and close and when the sidebar changes
    // width. The nav may scroll (its own box then keeps its size): what is
    // watched is the content, every section and every list in it.
    const resized = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(place);
    resized?.observe(nav);
    for (const el of nav.querySelectorAll(':scope > div, ul')) resized?.observe(el);
    return () => {
      cancelAnimationFrame(frame);
      resized?.disconnect();
    };
  }, [pillId, collapsed, openKey, sections]);

  // The rail's panels: one open at a time.
  const [flyout, setFlyout] = useState<string | null>(null);
  const flyoutBy = useRef<'pointer' | 'keyboard'>('pointer');
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const hover = (id: string | null, delay: number) => {
    clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      flyoutBy.current = 'pointer';
      setFlyout(id);
    }, delay);
  };
  useEffect(() => () => clearTimeout(timer.current), []);

  const focusables = () =>
    Array.from(root.current?.querySelectorAll<HTMLElement>('[data-nav-focus]') ?? []).filter(
      (el) => !el.closest('[inert]'),
    );
  const focusItem = (id: string | undefined) => {
    if (!id) return;
    rows.current.get(id)?.querySelector<HTMLElement>('[data-nav-focus]')?.focus();
  };

  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    const from = (e.target as HTMLElement).closest<HTMLElement>('[data-nav-focus]');
    if (!from || !root.current?.contains(from)) return;
    const all = focusables();
    const at = all.indexOf(from);
    const id = from.dataset.itemId ?? '';
    const node = nodes.get(id);
    switch (e.key) {
      case 'ArrowDown':
        all[Math.min(all.length - 1, at + 1)]?.focus();
        break;
      case 'ArrowUp':
        all[Math.max(0, at - 1)]?.focus();
        break;
      case 'Home':
        all[0]?.focus();
        break;
      case 'End':
        all[all.length - 1]?.focus();
        break;
      case 'ArrowRight':
        if (!node?.kids.length) return;
        if (collapsed) {
          flyoutBy.current = 'keyboard';
          setFlyout(id);
        } else if (!isOpen(id)) setOpen(id, true);
        else focusItem(node.kids[0]?.id);
        break;
      case 'ArrowLeft':
        if (node?.kids.length && isOpen(id) && !collapsed) setOpen(id, false);
        else focusItem(node?.parent);
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  const baseId = useId();
  const container = usePortalContainer();

  // The rail's labels, in tooltips: one Radix tooltip per top entry, kept in
  // both modes (open only in the rail) so that switching does not rebuild rows.
  const [tip, setTip] = useState<string | null>(null);

  /**
   * One entry: its row, and its children (in the tree, or in a rail's panel).
   * The tree has the same elements full and collapsed: what changes is styled
   * (labels fade, branches close), so the change can be animated.
   */
  const renderItem = (item: SideNavItem, level: number, place: 'tree' | 'panel'): ReactNode => {
    const node = nodes.get(item.id);
    const kids = node?.kids ?? [];
    const hasKids = kids.length > 0;
    const inTree = place === 'tree';
    const rail = collapsed && inTree;
    const opened = !inTree || isOpen(item.id);
    const shown = !inTree || (opened && !collapsed);
    const active = item.id === activeId;
    const trail = !active && activePath.includes(item.id);
    const branchId = `${baseId}-${item.id}`;
    const badgeId = item.badge !== undefined ? `${baseId}-${item.id}-badge` : undefined;
    const flies = inTree && level === 1 && hasKids;

    const content = (
      <>
        {item.icon ? (
          <span className={styles.icon} aria-hidden>
            {item.icon}
          </span>
        ) : null}
        <span className={styles.label}>{item.label}</span>
      </>
    );
    const common = {
      'data-nav-focus': '',
      'data-item-id': item.id,
    };
    const main = item.href ? (
      renderLink({
        href: item.href,
        className: cx(styles.link),
        children: content,
        'aria-current': active ? 'page' : undefined,
        'aria-describedby': badgeId,
        title: rail ? undefined : item.title,
        onClick: place === 'panel' ? () => setFlyout(null) : undefined,
        ...common,
        ...item.linkProps,
      })
    ) : (
      <button
        type="button"
        className={styles.link}
        aria-expanded={inTree && hasKids ? (rail ? flyout === item.id : opened) : undefined}
        aria-controls={inTree && hasKids && !rail ? branchId : undefined}
        aria-describedby={badgeId}
        title={rail ? undefined : item.title}
        onClick={() => {
          if (rail && hasKids) {
            flyoutBy.current = 'keyboard';
            setFlyout(flyout === item.id ? null : item.id);
          } else if (hasKids && inTree) setOpen(item.id, !opened);
        }}
        {...common}
      >
        {content}
        {inTree && hasKids ? <ChevronRight className={styles.chevron} aria-hidden /> : null}
      </button>
    );
    const tipped =
      inTree && level === 1 && !hasKids && isValidElement(main) ? (
        <TooltipPrimitive.Root
          open={rail && tip === item.id}
          onOpenChange={(on) => setTip(on && collapsed ? item.id : null)}
        >
          <TooltipPrimitive.Trigger asChild>{main}</TooltipPrimitive.Trigger>
          <TooltipPrimitive.Portal container={container}>
            <TooltipPrimitive.Content className={tipStyles.content} side="right" sideOffset={10}>
              {item.label}
            </TooltipPrimitive.Content>
          </TooltipPrimitive.Portal>
        </TooltipPrimitive.Root>
      ) : (
        main
      );

    const row = (
      <div
        ref={inTree ? rowRef(item.id) : undefined}
        className={styles.row}
        data-active={active || undefined}
        data-trail={trail || undefined}
        data-pill={inTree && item.id === pillId ? true : undefined}
        data-has-toggle={inTree && hasKids && item.href ? true : undefined}
        onPointerEnter={rail && hasKids ? () => hover(item.id, 90) : undefined}
        onPointerLeave={rail && hasKids ? () => hover(null, 200) : undefined}
      >
        {tipped}
        {item.badge !== undefined ? (
          <>
            <span className={styles.badge} data-tone={item.badgeTone ?? 'neutral'} aria-hidden>
              {item.badge}
            </span>
            {/* what the link is described by: the badge in words */}
            <span id={badgeId} hidden>
              {item.badgeLabel ?? String(item.badge)}
            </span>
          </>
        ) : null}
        {inTree && hasKids && item.href ? (
          <button
            type="button"
            className={styles.toggle}
            aria-expanded={opened}
            aria-controls={branchId}
            aria-label={opened ? collapseLabel(item.label) : expandLabel(item.label)}
            inert={rail}
            onClick={() => setOpen(item.id, !opened)}
          >
            <ChevronRight className={styles.chevron} aria-hidden />
          </button>
        ) : null}
      </div>
    );

    return (
      <li key={item.id} className={styles.item} data-level={level} data-open={hasKids ? shown : undefined}>
        {flies ? (
          <PopoverPrimitive.Root
            open={rail && flyout === item.id}
            onOpenChange={(on) => {
              if (!on) setFlyout(null);
            }}
          >
            <PopoverPrimitive.Anchor asChild>{row}</PopoverPrimitive.Anchor>
            <PopoverPrimitive.Portal container={container}>
              <PopoverPrimitive.Content
                className={styles.panel}
                side="right"
                align="start"
                sideOffset={10}
                collisionPadding={8}
                onPointerEnter={() => clearTimeout(timer.current)}
                onPointerLeave={() => hover(null, 200)}
                onOpenAutoFocus={(e) => {
                  if (flyoutBy.current === 'pointer') e.preventDefault();
                }}
                onCloseAutoFocus={(e) => {
                  e.preventDefault();
                  if (flyoutBy.current === 'keyboard') focusItem(item.id);
                }}
              >
                <div className={styles.panelHead}>
                  {item.href ? (
                    renderLink({
                      href: item.href,
                      className: cx(styles.panelTitle),
                      children: item.label,
                      'aria-current': active ? 'page' : undefined,
                      onClick: () => setFlyout(null),
                    })
                  ) : (
                    <span className={styles.panelTitle}>{item.label}</span>
                  )}
                </div>
                <ul className={styles.list} data-level={level + 1} data-place="panel">
                  {kids.map((k) => renderItem(k, level + 1, 'panel'))}
                </ul>
              </PopoverPrimitive.Content>
            </PopoverPrimitive.Portal>
          </PopoverPrimitive.Root>
        ) : (
          row
        )}
        {hasKids ? (
          <div id={branchId} className={styles.branch} data-open={shown} inert={!shown}>
            <div className={styles.branchInner}>
              <ul className={styles.list} data-level={level + 1}>
                {kids.map((k) => renderItem(k, level + 1, place))}
              </ul>
            </div>
          </div>
        ) : null}
      </li>
    );
  };

  return (
    <TooltipPrimitive.Provider delayDuration={250}>
      <nav
        ref={root}
        aria-label={label}
        data-collapsed={collapsed || undefined}
        className={cx(styles.root, className)}
        onKeyDown={onKeyDown}
      >
        <span className={styles.pill} aria-hidden />
        {sections
          .filter((s) => s.items.length > 0)
          .map((s) => (
            <div key={s.id} className={styles.section}>
              {s.title ? (
                <div className={styles.sectionHead}>
                  <span className={styles.sectionTitle}>{s.title}</span>
                  {s.action ? (
                    <span className={styles.sectionAction} inert={collapsed}>
                      {s.action}
                    </span>
                  ) : null}
                </div>
              ) : null}
              <ul className={styles.list} data-level={1}>
                {s.items.map((item) => renderItem(item, 1, 'tree'))}
              </ul>
            </div>
          ))}
      </nav>
    </TooltipPrimitive.Provider>
  );
}
