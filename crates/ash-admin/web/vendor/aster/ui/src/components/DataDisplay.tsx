import { ArrowLeft, Check, ChevronsUpDown, Copy, Ellipsis } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';
import {
  Fragment,
  type HTMLAttributes,
  isValidElement,
  type ReactNode,
  useEffect,
  useRef,
  useState,
} from 'react';

import { cx } from '../utils/cx';
import styles from './DataDisplay.module.css';
import { IconButton } from './IconButton';
import { Menu } from './Menu';
import { useOverflowFit } from './OverflowList';
import { Sticky } from './Sticky';
import { VisuallyHidden } from './Text';

export type KeyValuePair = readonly [label: ReactNode, value: ReactNode];

function blank(v: ReactNode): boolean {
  return v === null || v === undefined || v === '' || v === false || (Array.isArray(v) && v.length === 0);
}

/** Named values, one per line; pairs without a value are left out. */
export function KeyValue({
  pairs,
  layout = 'columns',
  className,
}: {
  pairs: readonly KeyValuePair[];
  layout?: 'columns' | 'stacked';
  className?: string;
}) {
  return (
    <dl data-layout={layout} className={cx(styles.kv, 'kv', className)}>
      {pairs
        .filter(([, v]) => !blank(v))
        .map(([k, v], i) => (
          <Fragment key={i}>
            <dt>{k}</dt>
            <dd>{v}</dd>
          </Fragment>
        ))}
    </dl>
  );
}

export interface CodeBlockProps extends HTMLAttributes<HTMLPreElement> {
  /** The text; it is shown as text, whatever it contains. */
  children: string;
  /** Break long lines instead of scrolling sideways. */
  wrap?: boolean;
  /** A button to copy the text. */
  copyLabel?: string;
  copiedLabel?: string;
}

/** Text to be read exactly: a log, JSON, a command. */
export function CodeBlock({ children, wrap, copyLabel, copiedLabel, className, ...rest }: CodeBlockProps) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(false), 1600);
    return () => clearTimeout(t);
  }, [copied]);
  return (
    <div className={styles.code}>
      <pre {...rest} data-wrap={wrap || undefined} className={cx(styles.pre, className)}>
        {children}
      </pre>
      {copyLabel ? (
        <IconButton
          className={styles.copy}
          size="sm"
          variant="secondary"
          label={copied ? (copiedLabel ?? copyLabel) : copyLabel}
          icon={copied ? <Check /> : <Copy />}
          onClick={() => {
            void navigator.clipboard.writeText(children).then(
              () => setCopied(true),
              () => undefined,
            );
          }}
        />
      ) : null}
    </div>
  );
}

/** One entry of a crumb's menu: a sibling to switch to. */
export interface CrumbOption {
  label: ReactNode;
  /** Rendered by `renderLink`, as a crumb's is. */
  to?: string;
  /** For an entry that is not a link. */
  onSelect?: () => void;
  icon?: ReactNode;
  /** The one the page is on: ticked. */
  current?: boolean;
}

export interface Crumb {
  label: ReactNode;
  /** Rendered by `renderLink`; the last crumb has none. */
  to?: string;
  /** Before the label. */
  icon?: ReactNode;
  /** Its siblings, to switch to: a small button after the crumb opens them. */
  menu?: readonly CrumbOption[];
  /** The name of that button ("Switch service"). */
  menuLabel?: string;
}

export interface BreadcrumbsProps {
  items: readonly Crumb[];
  /** How a crumb with `to` becomes a link (the router's `<Link>`). */
  renderLink: (to: string, label: ReactNode) => ReactNode;
  label?: string;
  /**
   * The most crumbs shown (two at least). With more, the first and the last
   * ones stay and the ones between go into the menu of a "…" button.
   * `auto`: as many as fit on one line, measured; the first and the last
   * always stay, and the last gives way with an ellipsis when even they do
   * not fit.
   */
  maxItems?: number | 'auto';
  /** The name of the "…" button. */
  moreLabel?: string;
}

/** A row of a crumb's menu: a link where it has somewhere to go, else an action. */
function crumbRow(option: CrumbOption, key: number, renderLink: BreadcrumbsProps['renderLink']): ReactNode {
  const inner = (
    <>
      {option.icon}
      <span className={styles.crumbRowLabel}>{option.label}</span>
      {option.current ? <Check className={styles.crumbRowTick} aria-hidden /> : null}
    </>
  );
  const link = option.to !== undefined ? renderLink(option.to, inner) : null;
  return isValidElement(link) ? (
    // the link itself is the menu's item: Enter follows it, as a click does
    <DropdownMenu.Item
      key={key}
      asChild
      className={styles.crumbRow}
      aria-current={option.current ? 'page' : undefined}
      onSelect={option.onSelect}
    >
      {link}
    </DropdownMenu.Item>
  ) : (
    <DropdownMenu.Item
      key={key}
      className={styles.crumbRow}
      aria-current={option.current ? 'true' : undefined}
      onSelect={option.onSelect}
    >
      {inner}
    </DropdownMenu.Item>
  );
}

/**
 * How many crumbs fit on the line (as a `maxItems`), measured on a row of
 * all of them with a "…" button after; undefined when they all fit.
 */
function fitCrumbs(list: HTMLOListElement | null, count: number): number | undefined {
  if (!list || count <= 2) return undefined;
  const cells = Array.from(list.children);
  const width = (el: Element | undefined) => el?.getBoundingClientRect().width ?? 0;
  // crumb, separator, crumb, ...: the crumbs stand at the even places
  const crumbs = Array.from({ length: count }, (_, i) => width(cells[i * 2]));
  const more = width(cells.find((li) => li instanceof HTMLElement && li.dataset.crumbProbe !== undefined));
  const gap = parseFloat(getComputedStyle(list).columnGap) || 0;
  const step = width(cells[1]) + 2 * gap; // a separator, with the gap on either side
  const room = list.clientWidth + 0.5;
  const sum = (from: number) => crumbs.slice(from).reduce((a, b) => a + b, 0);
  if (sum(0) + (count - 1) * step <= room) return undefined;
  for (let kept = count - 2; kept >= 1; kept--) {
    if ((crumbs[0] ?? 0) + more + sum(count - kept) + (kept + 1) * step <= room) return kept + 1;
  }
  return 2;
}

/** Where this page is, from the top. */
export function Breadcrumbs({
  items,
  renderLink,
  label = 'Breadcrumb',
  maxItems,
  moreLabel = 'More levels',
}: BreadcrumbsProps) {
  // maxItems="auto": measured on a row of every crumb, before it is painted
  const auto = maxItems === 'auto';
  const list = useRef<HTMLOListElement>(null);
  const { measuring, fit } = useOverflowFit(list, [items], () => fitCrumbs(list.current, items.length), auto);
  const most = maxItems === 'auto' ? fit : maxItems;
  // too many: the first, a button for the ones between, the last ones
  const kept = most !== undefined && items.length > Math.max(2, most) ? Math.max(2, most) - 1 : 0;
  const between = kept > 0 ? items.slice(1, items.length - kept) : [];
  const shown = kept > 0 ? [...items.slice(0, 1), ...items.slice(items.length - kept)] : items;

  const separator = (
    <li className={styles.crumbSep} aria-hidden>
      /
    </li>
  );
  return (
    <nav aria-label={label}>
      <ol
        ref={auto ? list : undefined}
        className={styles.crumbs}
        data-fit={auto ? 'auto' : undefined}
        data-measuring={(auto && measuring) || undefined}
      >
        {shown.map((c, i) => {
          const rich = c.icon !== undefined || c.menu !== undefined;
          const text =
            c.icon !== undefined ? (
              <>
                <span className={styles.crumbIcon} aria-hidden>
                  {c.icon}
                </span>
                {c.label}
              </>
            ) : (
              c.label
            );
          return (
            <Fragment key={i}>
              {i > 0 ? separator : null}
              {i === 1 && between.length > 0 ? (
                <>
                  <li className={styles.crumbRich}>
                    <Menu
                      align="start"
                      className={styles.crumbMenu}
                      trigger={
                        <button type="button" className={styles.crumbButton} aria-label={moreLabel}>
                          <Ellipsis aria-hidden />
                        </button>
                      }
                    >
                      {between.map((b, n) => crumbRow(b, n, renderLink))}
                    </Menu>
                  </li>
                  {separator}
                </>
              ) : null}
              <li
                className={cx(!c.to && styles.crumbNow, rich && styles.crumbRich) || undefined}
                aria-current={c.to ? undefined : 'page'}
              >
                {c.to ? renderLink(c.to, text) : text}
                {c.menu ? (
                  <Menu
                    align="start"
                    className={styles.crumbMenu}
                    trigger={
                      <button
                        type="button"
                        className={styles.crumbButton}
                        aria-label={c.menuLabel ?? 'Switch'}
                      >
                        <ChevronsUpDown aria-hidden />
                      </button>
                    }
                  >
                    {c.menu.map((option, n) => crumbRow(option, n, renderLink))}
                  </Menu>
                ) : null}
              </li>
            </Fragment>
          );
        })}
        {auto && measuring && items.length > 2 ? (
          // the "…" button, measured with the crumbs: its room is set aside
          <li data-crumb-probe="" aria-hidden inert className={styles.crumbRich}>
            <span className={styles.crumbButton}>
              <Ellipsis />
            </span>
          </li>
        ) : null}
      </ol>
    </nav>
  );
}

export interface PageHeaderProps {
  title: ReactNode;
  /** Above the title. */
  breadcrumbs?: ReactNode;
  /** After the title: its state. */
  badge?: ReactNode;
  /** Under the title: one line on what the page is for. */
  description?: ReactNode;
  actions?: ReactNode;
  className?: string;
  /** Before the title: the way back to where one came from (its label is the link's name). */
  back?: { label: ReactNode; to: string };
  /** How `back` becomes a link (the router's `<Link>`); a plain `<a>` when not given. */
  renderLink?: (to: string, label: ReactNode) => ReactNode;
  /** Under the title: a row of small facts (`PageMeta`s): a state, an owner, when it changed. */
  meta?: ReactNode;
  /** Under everything, on the header's lower edge: the `Tabs` of the page. */
  tabs?: ReactNode;
  /**
   * Stays at the top while the page scrolls under it: `true` on frosted
   * glass, with a hairline once it has; `edge` where it rests, on nothing of
   * its own (the frame's scroll edge, a progressive blur, parts it from the
   * page passing under, and its controls are glass themselves). Only its
   * title area and actions stay; its description, facts and tabs scroll.
   */
  sticky?: boolean | 'edge';
}

/** The top of a page: where it is, what it is, how it is, what can be done. */
export function PageHeader({
  title,
  breadcrumbs,
  badge,
  description,
  actions,
  className,
  back,
  renderLink,
  meta,
  tabs,
  sticky,
}: PageHeaderProps) {
  const arrow = back ? (
    <>
      <ArrowLeft aria-hidden />
      <VisuallyHidden>{back.label}</VisuallyHidden>
    </>
  ) : null;
  const titleRow = (
    <div className={styles.pageTitleRow}>
      {back ? (
        <span className={styles.pageBack} title={typeof back.label === 'string' ? back.label : undefined}>
          {renderLink ? renderLink(back.to, arrow) : <a href={back.to}>{arrow}</a>}
        </span>
      ) : null}
      <h1 className={styles.pageTitle}>{title}</h1>
      {badge}
    </div>
  );
  const sub = description ? <p className={styles.pageSub}>{description}</p> : null;
  const facts = meta ? <div className={styles.pageMeta}>{meta}</div> : null;
  const buttons = actions ? <div className={cx(styles.pageActions, 'page-actions')}>{actions}</div> : null;
  const tabRow = tabs ? <div className={styles.pageTabs}>{tabs}</div> : null;
  const classes = cx(styles.pageHead, 'page-head', className);
  if (sticky === 'edge') {
    // Only what says where one is and what one can do stays: the title and
    // the buttons. The rest (its words, its facts, its tabs) scrolls away
    // with the page, under the edge. It sticks a few pixels above where it
    // rests, so it is held (and the scroll edge comes in) only once the page
    // has begun to scroll.
    const below = sub || facts || tabRow;
    return (
      <>
        <Sticky
          top="calc(var(--page-top, 0px) - 4px)"
          data-scroll-edge=""
          data-below={below ? true : undefined}
          className={classes}
        >
          <div className={styles.pageHeadText}>
            {breadcrumbs}
            {titleRow}
          </div>
          {buttons}
        </Sticky>
        {below ? (
          <div className={styles.pageBelow} data-page-header-below="">
            {sub}
            {facts}
            {tabRow}
          </div>
        ) : null}
      </>
    );
  }
  const body = (
    <>
      <div className={styles.pageHeadText}>
        {breadcrumbs}
        {titleRow}
        {sub}
        {facts}
      </div>
      {buttons}
      {tabRow}
    </>
  );
  if (sticky) {
    return (
      // the tabs' own line is the lower edge: no second one under it
      <Sticky
        variant="glass"
        shadow={tabs ? undefined : 'line'}
        data-tabs={tabs ? true : undefined}
        className={classes}
      >
        {body}
      </Sticky>
    );
  }
  return (
    <div className={classes} data-tabs={tabs ? true : undefined}>
      {body}
    </div>
  );
}

export interface PageMetaProps extends HTMLAttributes<HTMLSpanElement> {
  /** What the fact is ("Team"), quieter than its value. */
  label?: ReactNode;
  icon?: ReactNode;
}

/** One small fact in a `PageHeader`'s `meta`: a label and its value, a line between it and the next. */
export function PageMeta({ label, icon, className, children, ...rest }: PageMetaProps) {
  return (
    <span {...rest} className={cx(styles.pageMetaItem, className)}>
      {icon}
      {label !== undefined ? <span className={styles.pageMetaLabel}>{label}</span> : null}
      {children}
    </span>
  );
}
