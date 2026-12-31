import { Menu as MenuIcon, Search } from 'lucide-react';
import {
  createContext,
  type ReactNode,
  type RefObject,
  use,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { Link, useLocation } from 'react-router';

import { Button, cx, IconButton } from '@aster/ui';

import { Centered } from '../components/common';
import { COMPACT, useMediaQuery } from '../hooks/useMediaQuery';
import { useKitText } from '../text';
import styles from './Shell.module.css';

/** What the application is called, at the head of the sidebar and of the bar on a phone. */
export interface Brand {
  /** The logo's address (an imported image); none: the name alone. */
  logo?: string;
  /** The product's name: "Aster", "Example Store". */
  name: ReactNode;
  /** What this application of it is: "Console", "Back office". */
  sub?: ReactNode;
  /** Where the brand leads: the first page. */
  home: string;
}

interface FrameValue {
  /** On a phone or a narrow tablet the sidebar is a drawer; undefined where it stands beside the page. */
  drawer?: { open: boolean; onClose: () => void };
}

const FrameContext = createContext<FrameValue>({});

/**
 * The frame's state for what is drawn inside it: the sidebar asks whether it
 * is a drawer, and something that opens a dialog from the drawer closes the
 * drawer first (`useFrame().drawer?.onClose()`).
 */
export function useFrame(): FrameValue {
  return use(FrameContext);
}

export interface AppFrameProps {
  brand: Brand;
  /** The page's name: what tests and styles find it by (`main[data-page]`). */
  page: string;
  /**
   * The liquid look: glass only on what floats and stays (the sidebar's
   * chosen entry, a page's buttons in its head), the page lying flat under
   * it, on no sheet of its own. Without it the page lies on a sheet.
   */
  look?: 'liquid';
  /** The navigation: a `<Sidebar>`. */
  sidebar: ReactNode;
  /** Opens the search (the command palette): the button in the bar on a phone. */
  onSearch?: () => void;
  /** What lies over the frame: the command palette, dialogs opened from the navigation. */
  overlays?: ReactNode;
  /** The page: the router's `<Outlet />`, or what stands in for it. */
  children: ReactNode;
}

/**
 * The frame of every signed-in page: the navigation at the side, the page in
 * its sheet. On a phone (COMPACT) the navigation is a drawer, opened from a
 * bar at the top.
 */
export function AppFrame({ brand, page, look, sidebar, onSearch, overlays, children }: AppFrameProps) {
  const { t } = useKitText();
  const location = useLocation();
  const main = useRef<HTMLElement>(null);
  const compact = useMediaQuery(COMPACT);
  // The drawer is open on the page it was opened on: going anywhere closes it.
  const [drawerAt, setDrawerAt] = useState<string | null>(null);
  const drawer = compact && drawerAt === location.key;
  const menuButton = useRef<HTMLButtonElement>(null);
  const wasOpen = useRef(false);

  // A new page starts at its top (at once: the panel scrolls smoothly otherwise).
  useEffect(() => {
    main.current?.scrollTo({ top: 0, behavior: 'instant' });
  }, [location.pathname]);

  // The open drawer closes with Escape (a menu open in it closes first: it
  // takes the key), and gives the focus back to the button that opened it.
  useEffect(() => {
    if (wasOpen.current && !drawer) {
      const focus = document.activeElement;
      if (!focus || focus === document.body || focus.closest('[data-drawer]')) {
        menuButton.current?.focus({ preventScroll: true });
      }
    }
    wasOpen.current = drawer;
    if (!drawer) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !event.defaultPrevented) setDrawerAt(null);
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [drawer]);

  const frame = useMemo<FrameValue>(
    () => (compact ? { drawer: { open: drawer, onClose: () => setDrawerAt(null) } } : {}),
    [compact, drawer],
  );

  return (
    <FrameContext value={frame}>
      <div className={cx(styles.frame, 'frame')} data-compact={compact || undefined} data-look={look}>
        <header className={styles.bar} inert={drawer}>
          <IconButton
            ref={menuButton}
            name="menu"
            label={t('shell.openNav')}
            icon={<MenuIcon />}
            tooltip={false}
            aria-expanded={drawer}
            aria-controls="sidebar"
            onClick={() => setDrawerAt(location.key)}
          />
          <Link to={brand.home} className={styles.barBrand}>
            {brand.logo ? (
              <img className={styles.barLogo} src={brand.logo} alt="" width="26" height="26" />
            ) : null}
            <span className={styles.brandName}>
              {brand.name}
              {brand.sub ? <span className={styles.brandSub}>{brand.sub}</span> : null}
            </span>
          </Link>
          {onSearch ? (
            <IconButton
              name="search"
              label={t('shell.search')}
              icon={<Search />}
              tooltip={false}
              onClick={onSearch}
            />
          ) : null}
        </header>
        {sidebar}
        {compact ? (
          <div
            className={styles.scrim}
            data-open={drawer || undefined}
            onClick={() => setDrawerAt(null)}
            aria-hidden
          />
        ) : null}
        <div className={styles.stage} inert={drawer}>
          <main ref={main} id="main" tabIndex={-1} data-page={page} className={cx(styles.main, 'main')}>
            <ScrollEdge main={main} />
            {/* keyed by the path: each page arrives with its own entrance */}
            <div key={location.pathname} className={styles.content}>
              {children}
            </div>
          </main>
        </div>
        {overlays}
      </div>
    </FrameContext>
  );
}

/**
 * The top edge of the page's panel, while a page's head stays there
 * (`PageHeader sticky="edge"`) and the page scrolls under it: a progressive
 * blur, strongest at the edge and gone a little below the head, with a
 * breath of the frame's colour, so what passes under the head is softened
 * away without the hard edge of a frosted slab. Layers of rising blur, each
 * masked to its own band, make the gradient (one blur cannot vary).
 *
 * The scroller shares the header's bottom edge with the blur, anchor
 * scrolling and other sticky elements that need to stay below the header.
 */
function ScrollEdge({ main }: { main: RefObject<HTMLElement | null> }) {
  useEffect(() => {
    const root = main.current;
    if (!root) return;
    let head: HTMLElement | null = null;
    const fit = () => {
      if (!head) {
        root.style.removeProperty('--page-header-end');
        return;
      }
      const top = parseFloat(getComputedStyle(head).top) || 0;
      root.style.setProperty('--page-header-end', `${Math.ceil(top + head.offsetHeight)}px`);
    };
    const sizes = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(fit);
    // The top inset can change at a breakpoint without changing the header height.
    sizes?.observe(root);
    // pages arrive (lazily, after their data): look for the head again
    const find = () => {
      const next = root.querySelector<HTMLElement>('[data-scroll-edge]');
      if (next === head) return;
      if (head) sizes?.unobserve(head);
      head = next;
      if (head) sizes?.observe(head);
      fit();
    };
    const changes = new MutationObserver(find);
    changes.observe(root, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['data-scroll-edge'],
    });
    find();
    return () => {
      changes.disconnect();
      sizes?.disconnect();
      root.style.removeProperty('--page-header-end');
    };
  }, [main]);
  return (
    <div className={styles.scrollEdge} aria-hidden>
      <span />
      <span />
      <span />
      <span />
      <span />
      <span />
      <span />
    </div>
  );
}

/** The page a role does not include: shown in the frame, in place of the page. */
export function Forbidden({ appName, title, text }: { appName: string; title?: string; text?: string }) {
  const { t } = useKitText();
  const heading = title ?? t('page.forbidden');
  useEffect(() => {
    document.title = `${heading} · ${appName}`;
  }, [heading, appName]);
  return (
    <Centered>
      <div className={cx(styles.notFound, 'empty-page')}>
        <div className={styles.code}>403</div>
        <h1>{heading}</h1>
        <p>{text ?? t('page.forbiddenText')}</p>
      </div>
    </Centered>
  );
}

/** An address no page answers: the route `*`. */
export function NotFound({
  appName,
  home,
  title,
  homeLabel,
}: {
  appName: string;
  /** Where "back" leads: the first page. */
  home: string;
  title?: string;
  homeLabel?: string;
}) {
  const { t } = useKitText();
  const heading = title ?? t('page.notFound');
  useEffect(() => {
    document.title = `${heading} · ${appName}`;
  }, [heading, appName]);
  return (
    <Centered>
      <div className={cx(styles.notFound, 'empty-page')}>
        <div className={styles.code}>404</div>
        <h1>{heading}</h1>
        <Button asChild variant="secondary">
          <Link to={home}>{homeLabel ?? t('page.backHome')}</Link>
        </Button>
      </div>
    </Centered>
  );
}
