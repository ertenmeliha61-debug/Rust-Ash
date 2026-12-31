// Small pieces every page uses: they know the application's router and the
// language shown, which the component library (@aster/ui) does not.

import { ArrowRight } from 'lucide-react';
import { type ReactNode, useEffect, useState } from 'react';
import { Link, type LinkProps } from 'react-router';

import { Callout, Card, CardBody, CardHeader, cx, type Hue, Loading, Muted } from '@aster/ui';

import { errorCode, errorText } from '../errors';
import { dateTime, relTime, type Time, toDate } from '../format';
import { useLanguage } from '../i18n';
import { useKitText } from '../text';
import styles from './common.module.css';

/** A relative time ("3 minutes ago") that keeps itself current; the exact time on hover. */
export function TimeAgo({ at, fallback = '—' }: { at: Time; fallback?: ReactNode }) {
  const { lang } = useLanguage();
  const [, tick] = useState(0);
  useEffect(() => {
    const id = setInterval(() => tick((n) => n + 1), 30_000);
    return () => clearInterval(id);
  }, []);
  const d = toDate(at);
  if (!d) return <Muted faint>{fallback}</Muted>;
  return (
    <time className={styles.time} dateTime={d.toISOString()} title={dateTime(d)}>
      {relTime(d, lang)}
    </time>
  );
}

/** A link inside text or a table: to another page of the application. */
export function AppLink({ quiet, className, ...rest }: LinkProps & { quiet?: boolean }) {
  return <Link {...rest} data-quiet={quiet || undefined} className={cx(styles.link, className)} />;
}

/** "View all →" at the head of a card. */
export function MoreLink({ to, children }: { to: string; children: ReactNode }) {
  return (
    <Link to={to} className={styles.arrow}>
      {children}
      <ArrowRight />
    </Link>
  );
}

/** What went wrong with a call, in the user's language, with what the server said. */
export function ErrorBox({ error, className }: { error: unknown; className?: string }) {
  const { t, tx } = useKitText();
  return (
    <Callout
      tone="bad"
      title={tx(`error.${errorCode(error)}`, undefined, t('error.unknown'))}
      className={cx('error-box', className)}
    >
      {errorText(error)}
    </Callout>
  );
}

/** While a page's first data is on its way. */
export function PageLoading() {
  const { t } = useKitText();
  return <Loading label={t('common.loading')} />;
}

export interface PanelProps {
  id?: string;
  title: ReactNode;
  subtitle?: ReactNode;
  /** How many: a quiet figure after the title. */
  count?: ReactNode;
  icon?: ReactNode;
  actions?: ReactNode;
  /** Lets a table or a well run to the card's edge. */
  flush?: boolean;
  className?: string;
  children: ReactNode;
}

/** A titled card: the section of a page. Its id is the section's anchor. */
export function Panel({ id, title, subtitle, count, icon, actions, flush, className, children }: PanelProps) {
  return (
    <Card id={id} className={cx('panel', className)}>
      <CardHeader title={title} subtitle={subtitle} count={count} icon={icon} actions={actions} />
      <CardBody flush={flush}>{children}</CardBody>
    </Card>
  );
}

/** The column of cards a page is. */
export function Page({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cx(styles.page, className)}>{children}</div>;
}

/** Two columns of cards, the first wider; one column where there is no room. */
export function TwoColumns({ children }: { children: ReactNode }) {
  return <div className={cx(styles.grid2, 'cols')}>{children}</div>;
}

/** A small square of one of the series' colours: a legend's mark. */
export function Swatch({ hue }: { hue: Hue }) {
  return <span className={cx(styles.swatch, 'swatch')} data-hue={hue} aria-hidden />;
}

/** In the middle of the page: an empty state, "not found". */
export function Centered({ children }: { children: ReactNode }) {
  return <div className={styles.center}>{children}</div>;
}
