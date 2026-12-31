import {
  Languages,
  LogOut,
  Monitor,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Search,
  Sun,
  X,
} from 'lucide-react';
import { type ReactElement, type ReactNode, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router';

import {
  Avatar,
  cx,
  IconButton,
  Keys,
  Menu,
  MenuChoice,
  MenuItem,
  MenuLabel,
  MenuSeparator,
  SideNav,
  type SideNavSection,
  Tooltip,
} from '@aster/ui';

import { MOD_KEY, useHotkey } from '../hooks/useHotkey';
import { LANG_NAMES, LANGS, useLanguage } from '../i18n';
import { readNavOpen, useSidebarRail, useTheme, writeNavOpen } from '../preferences';
import { useKitText } from '../text';
import { type Brand, useFrame } from './AppFrame';
import styles from './Shell.module.css';

/** Who is signed in, at the foot of the sidebar. */
export interface SidebarUser {
  /** The name shown, and drawn as the avatar's initials. */
  name: string;
  /** The exact name behind it (an address, an account's id), on hover. */
  title?: string;
  /** Under the name: the role as a badge, the team. */
  meta?: ReactNode;
  /** In the rail, where only the avatar is left: the tooltip. The name without it. */
  summary?: string;
}

export interface SidebarProps {
  brand: Brand;
  /** The navigation's tree: sections of entries up to three levels deep (the library's SideNav). */
  sections: readonly SideNavSection[];
  /** The entry of the page shown. */
  activeId?: string;
  /** The entries open at first, until the user opens or closes one (kept in the browser). */
  defaultExpanded?: readonly string[];
  user: SidebarUser;
  /** Opens the search (the command palette); none: no search button. */
  onSearch?: () => void;
  /** Signs out; none: no way out is shown here. */
  onSignOut?: () => void;
  /** More entries of the brand's menu (`MenuItem`, `MenuSeparator`), after "collapse" and before "sign out". */
  menu?: ReactNode;
}

/**
 * The navigation at the side of the frame: the brand (its menu holds the
 * theme and the language), the search, the tree of pages and who is signed
 * in. `[` folds it into a rail of icons; on a phone it is the frame's
 * drawer. The application gives the tree and the user; the rest is the same
 * in every back office.
 */
export function Sidebar({
  brand,
  sections,
  activeId,
  defaultExpanded,
  user,
  onSearch,
  onSignOut,
  menu,
}: SidebarProps) {
  const { t } = useKitText();
  const { lang, setLang } = useLanguage();
  const { drawer } = useFrame();
  const { theme, setTheme } = useTheme();
  const { rail: railChosen, setRail } = useSidebarRail();
  const rail = railChosen && !drawer;
  const [menuOpen, setMenuOpen] = useState(false);
  useHotkey({ key: '[' }, () => setRail(!railChosen));
  // the drawer, opened, has the focus on its close button
  const close = useRef<HTMLButtonElement>(null);
  const opened = drawer?.open ?? false;
  useEffect(() => {
    if (opened) close.current?.focus({ preventScroll: true });
  }, [opened]);

  // The page's entry in view: one opened from an address may sit far down
  // the list, below what the sidebar shows at first.
  const aside = useRef<HTMLElement>(null);
  const hidden = drawer ? !drawer.open : false;
  useEffect(() => {
    if (hidden) return;
    const reveal = () =>
      aside.current
        ?.querySelector<HTMLElement>('[aria-current="page"]')
        ?.scrollIntoView?.({ block: 'nearest' });
    // now, and again once a branch that had to open for it has finished opening
    const frame = requestAnimationFrame(reveal);
    const later = setTimeout(reveal, 450);
    return () => {
      cancelAnimationFrame(frame);
      clearTimeout(later);
    };
  }, [activeId, hidden]);

  // Which entries are open: what the user left open, or the application's choice at first.
  const [expanded, setExpanded] = useState<string[]>(() => readNavOpen() ?? [...(defaultExpanded ?? [])]);
  const changeExpanded = (next: string[]) => {
    setExpanded(next);
    writeNavOpen(next);
  };

  // the rail's labels: the tooltips are always there (switching modes does
  // not rebuild the button), shown only in the rail
  const railTip = (content: string, node: ReactElement) => (
    <Tooltip content={content} side="right" disabled={!rail}>
      {node}
    </Tooltip>
  );

  return (
    <aside
      ref={aside}
      id="sidebar"
      className={styles.sidebar}
      data-rail={rail || undefined}
      data-drawer={drawer ? true : undefined}
      data-open={drawer?.open || undefined}
      role={drawer ? 'dialog' : undefined}
      aria-modal={drawer?.open || undefined}
      aria-label={drawer ? t('nav.label') : undefined}
      inert={drawer ? !drawer.open : undefined}
    >
      {/* The brand opens the menu; beside it, collapsing the sidebar. In the
          rail only the logo is left, and it expands. */}
      <div className={styles.head}>
        <Menu
          align="start"
          open={menuOpen && !rail}
          onOpenChange={(next) => {
            // in the rail the logo is the way back out: it expands, no menu
            if (!rail) setMenuOpen(next);
            else if (next) setRail(false);
          }}
          trigger={
            <button
              type="button"
              className={styles.brand}
              aria-label={rail ? t('shell.expandSidebar') : undefined}
            >
              <span className={styles.brandMark}>
                {brand.logo ? (
                  <img className={styles.brandLogo} src={brand.logo} alt="" width="30" height="30" />
                ) : null}
                <PanelLeftOpen className={styles.brandExpand} aria-hidden />
              </span>
              <span className={styles.brandName}>
                {brand.name}
                {brand.sub ? <span className={styles.brandSub}>{brand.sub}</span> : null}
              </span>
            </button>
          }
        >
          <MenuLabel>{t('shell.theme')}</MenuLabel>
          <MenuChoice checked={theme === 'dark'} onSelect={() => setTheme('dark')} icon={<Moon />}>
            {t('shell.themeDark')}
          </MenuChoice>
          <MenuChoice checked={theme === 'light'} onSelect={() => setTheme('light')} icon={<Sun />}>
            {t('shell.themeLight')}
          </MenuChoice>
          <MenuChoice checked={theme === 'system'} onSelect={() => setTheme('system')} icon={<Monitor />}>
            {t('shell.themeSystem')}
          </MenuChoice>
          <MenuSeparator />
          <MenuLabel>{t('common.language')}</MenuLabel>
          {LANGS.map((l) => (
            <MenuChoice key={l} checked={lang === l} onSelect={() => setLang(l)} icon={<Languages />}>
              {LANG_NAMES[l]}
            </MenuChoice>
          ))}
          {drawer && !menu && !onSignOut ? null : <MenuSeparator />}
          {drawer ? null : (
            <MenuItem
              icon={<PanelLeftClose />}
              trailing={<Keys keys={['[']} />}
              onSelect={() => setRail(true)}
            >
              {t('shell.collapseSidebar')}
            </MenuItem>
          )}
          {menu}
          {onSignOut ? (
            <MenuItem icon={<LogOut />} onSelect={onSignOut}>
              {t('login.signOut')}
            </MenuItem>
          ) : null}
        </Menu>
        <div className={styles.headActions} inert={rail}>
          {drawer ? (
            <IconButton
              ref={close}
              name="close-nav"
              label={t('shell.closeNav')}
              icon={<X />}
              tooltip={false}
              onClick={drawer.onClose}
            />
          ) : (
            <IconButton
              name="sidebar"
              label={t('shell.collapseSidebar')}
              icon={<PanelLeftClose />}
              onClick={() => setRail(true)}
            />
          )}
        </div>
      </div>

      {onSearch
        ? railTip(
            t('shell.search'),
            <button
              type="button"
              className={styles.search}
              onClick={() => {
                // the search opens over the page: the drawer gives way to it
                drawer?.onClose();
                onSearch();
              }}
              aria-keyshortcuts="Meta+K Control+K"
            >
              <Search aria-hidden />
              <span className={styles.searchText}>{t('shell.search')}</span>
              <span className={styles.searchKeys} aria-hidden>
                {MOD_KEY === '⌘' ? '⌘K' : 'Ctrl K'}
              </span>
            </button>,
          )
        : null}

      <SideNav
        className={cx(styles.nav, 'side')}
        label={t('nav.label')}
        sections={sections}
        activeId={activeId}
        collapsed={rail}
        expanded={expanded}
        onExpandedChange={changeExpanded}
        expandLabel={(name) => t('nav.show', { name })}
        collapseLabel={(name) => t('nav.hide', { name })}
        renderLink={({ href, ...rest }) => <Link to={href} {...rest} />}
      />

      {railTip(
        user.summary ?? user.name,
        <div className={cx(styles.who, 'who')} tabIndex={rail ? 0 : undefined}>
          <Avatar name={user.name} size="lg" />
          <div className={styles.whoText}>
            <span className={cx(styles.whoName, 'who-name')} title={user.title}>
              {user.name}
            </span>
            {user.meta ? <div className={styles.whoMeta}>{user.meta}</div> : null}
          </div>
          {onSignOut ? (
            <div className={styles.whoSignout} inert={rail}>
              <IconButton name="signout" label={t('login.signOut')} icon={<LogOut />} onClick={onSignOut} />
            </div>
          ) : null}
        </div>,
      )}
    </aside>
  );
}
