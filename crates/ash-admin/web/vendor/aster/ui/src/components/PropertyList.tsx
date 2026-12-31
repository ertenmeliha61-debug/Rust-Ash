import { Info } from 'lucide-react';
import { createContext, type CSSProperties, type HTMLAttributes, type ReactNode, use, useId } from 'react';

import { cx } from '../utils/cx';
import { CopyButton } from './CopyField';
import { Skeleton } from './Feedback';
import styles from './PropertyList.module.css';
import { Tooltip } from './Tooltip';

export interface PropertyItem {
  /** Identifies the item among its siblings; by default its place in the list. */
  key?: string;
  label: ReactNode;
  /** What it is. Nothing (null, an empty string, an empty list) shows as a dash. */
  value?: ReactNode;
  /** Explains the label, in a tooltip behind a small glyph after it. */
  help?: ReactNode;
  /** A text to copy: a button after the value, shown under the pointer and on focus. */
  copy?: string;
  /** A small control at the end of the value: "Edit", "Rotate". */
  action?: ReactNode;
  /** How many columns it takes; `full` takes the row (a long description, a list of chips). */
  span?: 1 | 2 | 3 | 'full';
  /** The value in mono: an identifier, an address, a digest. */
  mono?: boolean;
  /** Leaves the item out (what the reader may not see, what does not apply). */
  hidden?: boolean;
}

interface Shared {
  columns: 1 | 2 | 3 | 'auto';
  layout: 'stacked' | 'inline' | 'table';
  density: 'comfortable' | 'compact';
  emptyText: ReactNode;
  loading: boolean;
  copyLabel: string;
  copiedLabel: string;
  helpLabel: string;
  labelWidth?: number | string;
}

const SharedContext = createContext<Shared | null>(null);

export interface PropertyListProps extends Omit<HTMLAttributes<HTMLElement>, 'children'> {
  /** The facts, in order. For titled groups, give `PropertyGroup` children instead. */
  items?: readonly PropertyItem[];
  /** `PropertyGroup`s: the same list under several headings. */
  children?: ReactNode;
  /** How many items stand side by side; `auto` fits as many as the width takes. */
  columns?: 1 | 2 | 3 | 'auto';
  /**
   * `stacked`: the label above its value (the body of a page). `inline`: the
   * label at the start of a line and the value at its end (a summary in a
   * narrow card). `table`: a column of labels and a column of values with
   * hairlines between the rows (a drawer, a dialog).
   */
  layout?: 'stacked' | 'inline' | 'table';
  density?: 'comfortable' | 'compact';
  /** What stands for a value that is not there. */
  emptyText?: ReactNode;
  /** The values are on their way: skeletons in their place, the labels as they will be. */
  loading?: boolean;
  /** With `layout="table"`: the width of the label column (by default, that of its longest label). */
  labelWidth?: number | string;
  copyLabel?: string;
  copiedLabel?: string;
  /** The name of the glyph that holds an item's `help`, where the help is not plain text. */
  helpLabel?: string;
}

function blank(v: ReactNode): boolean {
  return v === null || v === undefined || v === '' || v === false || (Array.isArray(v) && v.length === 0);
}

/** How wide the skeleton of the nth value is: uneven, as real values are. */
const WIDTHS = ['62%', '44%', '78%', '36%', '54%', '70%'];

interface ItemsProps extends HTMLAttributes<HTMLElement> {
  items: readonly PropertyItem[];
  shared: Shared;
}

/** The list itself: a `<dl>` whose items are a label and its value each. */
function Items({ items, shared, className, style, ...rest }: ItemsProps) {
  const { columns, layout, density, emptyText, loading, copyLabel, copiedLabel, helpLabel, labelWidth } =
    shared;
  const shown = items.filter((item) => !item.hidden);
  const width = typeof labelWidth === 'number' ? `${labelWidth}px` : labelWidth;
  return (
    <dl
      {...rest}
      aria-busy={loading || undefined}
      data-layout={layout}
      data-columns={columns}
      data-density={density}
      className={cx(styles.list, className)}
      style={width === undefined ? style : ({ ...style, '--_label': width } as CSSProperties)}
    >
      {shown.map((item, i) => (
        <div key={item.key ?? i} className={styles.item} data-span={item.span}>
          <dt className={styles.label}>
            <span className={styles.labelText}>{item.label}</span>
            {item.help ? (
              <Tooltip content={item.help}>
                <button
                  type="button"
                  className={styles.help}
                  aria-label={typeof item.help === 'string' ? item.help : helpLabel}
                >
                  <Info />
                </button>
              </Tooltip>
            ) : null}
          </dt>
          <dd className={styles.value} data-mono={item.mono || undefined}>
            {loading ? (
              <Skeleton width={WIDTHS[i % WIDTHS.length]} height={12} className={styles.skeleton} />
            ) : (
              <>
                {blank(item.value) ? (
                  <span className={styles.empty}>{emptyText}</span>
                ) : (
                  <span className={styles.content}>{item.value}</span>
                )}
                {item.copy ? (
                  <CopyButton
                    value={item.copy}
                    label={copyLabel}
                    copiedLabel={copiedLabel}
                    className={styles.copy}
                  />
                ) : null}
                {item.action ? <span className={styles.action}>{item.action}</span> : null}
              </>
            )}
          </dd>
        </div>
      ))}
    </dl>
  );
}

/**
 * The facts of a record: what a service runs, who owns a token, where a
 * build came from. Labels with their values in one, two or three columns,
 * stacked, inline or as a table; a value can be copied, explained, acted
 * on, and a missing one shows as a dash (the list keeps its shape, loading
 * or not).
 *
 * `KeyValue` is the plainer relative: two columns of text that leave blank
 * pairs out, for a handful of facts with nothing to do on them. Use
 * `PropertyList` for the body of a record's page or drawer.
 */
export function PropertyList({
  items,
  children,
  columns = 1,
  layout = 'stacked',
  density = 'comfortable',
  emptyText = '—',
  loading = false,
  labelWidth,
  copyLabel = 'Copy',
  copiedLabel = 'Copied',
  helpLabel = 'More information',
  className,
  ...rest
}: PropertyListProps) {
  const shared: Shared = {
    columns,
    layout,
    density,
    emptyText,
    loading,
    copyLabel,
    copiedLabel,
    helpLabel,
    labelWidth,
  };
  // Without groups the list is the root: a `<dl>` and nothing around it.
  if (items && !children) return <Items {...rest} items={items} shared={shared} className={className} />;
  return (
    <div {...rest} data-layout={layout} data-density={density} className={cx(styles.root, className)}>
      {items ? <Items items={items} shared={shared} /> : null}
      <SharedContext value={shared}>{children}</SharedContext>
    </div>
  );
}

export interface PropertyGroupProps extends Omit<HTMLAttributes<HTMLElement>, 'title'> {
  title: ReactNode;
  /** Under the title: what these facts are about. */
  description?: ReactNode;
  /** At the end of the heading: "Edit". */
  actions?: ReactNode;
  items: readonly PropertyItem[];
  /** The heading level of the title. */
  level?: 3 | 4 | 5;
}

const DEFAULTS: Shared = {
  columns: 1,
  layout: 'stacked',
  density: 'comfortable',
  emptyText: '—',
  loading: false,
  copyLabel: 'Copy',
  copiedLabel: 'Copied',
  helpLabel: 'More information',
};

/** Some of a `PropertyList`'s facts under a heading of their own: "Runtime", "Network". */
export function PropertyGroup({
  title,
  description,
  actions,
  items,
  level = 3,
  className,
  ...rest
}: PropertyGroupProps) {
  const shared = use(SharedContext) ?? DEFAULTS;
  const titleId = useId();
  const Heading = `h${level}` as const;
  return (
    <section {...rest} aria-labelledby={titleId} className={cx(styles.group, className)}>
      <div className={styles.groupHead}>
        <div className={styles.groupText}>
          <Heading id={titleId} className={styles.groupTitle}>
            {title}
          </Heading>
          {description ? <div className={styles.groupDescription}>{description}</div> : null}
        </div>
        {actions ? <div className={styles.groupActions}>{actions}</div> : null}
      </div>
      <Items items={items} shared={shared} />
    </section>
  );
}
