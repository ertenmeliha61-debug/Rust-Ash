import { type HTMLAttributes, type ReactNode, type Ref } from 'react';

import { cx } from '../utils/cx';
import styles from './Card.module.css';

export interface CardProps extends HTMLAttributes<HTMLElement> {
  /** The inset of header, body and footer. */
  padding?: 'none' | 'md' | 'lg';
  /** Responds to the pointer: a card that is a link or a choice. */
  interactive?: boolean;
  as?: 'section' | 'div' | 'article' | 'aside';
  /** The sheet's own element: to measure it, scroll it, or watch its size. */
  ref?: Ref<HTMLElement>;
}

/** A raised sheet: the unit a page is laid out in. */
export function Card({
  padding = 'md',
  interactive,
  as: Tag = 'section',
  className,
  ref,
  ...rest
}: CardProps) {
  return (
    <Tag
      {...rest}
      // one element of four kinds, each an HTMLElement
      ref={ref as Ref<HTMLDivElement> | undefined}
      data-padding={padding}
      data-interactive={interactive || undefined}
      className={cx(styles.root, className)}
    />
  );
}

export interface CardHeaderProps extends Omit<HTMLAttributes<HTMLElement>, 'title'> {
  title: ReactNode;
  subtitle?: ReactNode;
  /** How many there are, a quiet figure after the title (`Releases 7`): instead of a subtitle that says it. */
  count?: ReactNode;
  /** A glyph in a round tile, before the title. */
  icon?: ReactNode;
  /** Controls at the far end: a segmented control, buttons. */
  actions?: ReactNode;
  /** The heading level of the title. */
  level?: 2 | 3 | 4;
  ref?: Ref<HTMLElement>;
}

export function CardHeader({
  title,
  subtitle,
  count,
  icon,
  actions,
  level = 2,
  className,
  ...rest
}: CardHeaderProps) {
  const Heading = `h${level}` as const;
  return (
    <header {...rest} className={cx(styles.header, className)}>
      {icon ? (
        <span className={styles.headerIcon} aria-hidden>
          {icon}
        </span>
      ) : null}
      <div className={styles.headerText}>
        <Heading className={styles.title}>
          {title}
          {count !== undefined && count !== null ? <span className={styles.count}>{count}</span> : null}
        </Heading>
        {subtitle ? <div className={styles.subtitle}>{subtitle}</div> : null}
      </div>
      {actions ? <div className={styles.actions}>{actions}</div> : null}
    </header>
  );
}

export interface CardBodyProps extends HTMLAttributes<HTMLDivElement> {
  /** Lets the content (a table, a well) run almost to the card's edge. */
  flush?: boolean;
  ref?: Ref<HTMLDivElement>;
}

export function CardBody({ flush, className, ...rest }: CardBodyProps) {
  return <div {...rest} data-flush={flush || undefined} className={cx(styles.body, className)} />;
}

export function CardFooter({ className, ...rest }: HTMLAttributes<HTMLElement> & { ref?: Ref<HTMLElement> }) {
  return <footer {...rest} className={cx(styles.footer, className)} />;
}

export interface WellProps extends HTMLAttributes<HTMLDivElement> {
  padding?: 'none' | 'md' | 'lg';
  /** A dotted ground, for charts. */
  dots?: boolean;
  ref?: Ref<HTMLDivElement>;
}

/** A hollow in a card: where a chart, a table or a group of values sits. */
export function Well({ padding = 'none', dots, className, ...rest }: WellProps) {
  return (
    <div
      {...rest}
      data-padding={padding}
      data-dots={dots || undefined}
      className={cx(styles.well, className)}
    />
  );
}
