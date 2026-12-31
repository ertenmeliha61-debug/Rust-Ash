import { Command } from 'cmdk';
import { ArrowRight, Languages, LogOut, Menu, Monitor, Search } from 'lucide-react';
import { createContext, type ReactNode, useCallback, useContext, useEffect, useRef, useState } from 'react';
import { Link, type LinkProps, useLocation, useNavigate } from 'react-router';

import { Button, Card, Dialog, Drawer, IconButton, Loading } from '../ui/common';
import { CommandItem } from '../ui/navigation';
import { type Lang, LOCALES, useKitText, useLanguage, useMediaQuery } from './state';
import { type Theme, useTheme } from './theme';
import './layout.css';

type Content = { children: ReactNode };
export function Centered({ children }: Content) {
  return <div className="admin-centered">{children}</div>;
}
export function PageLoading() {
  const { t } = useKitText();
  return (
    <Centered>
      <Loading label={t('common.loading')} />
    </Centered>
  );
}
export function NotFound({ appName, home }: { appName: string; home: string }) {
  const { t } = useKitText();
  return (
    <Centered>
      <div>
        <h1>{t('nav.notFound')}</h1>
        <Link to={home}>{appName}</Link>
      </div>
    </Centered>
  );
}
export function Page({ children }: Content) {
  return <div className="admin-page">{children}</div>;
}
export function AppLink({ quiet, ...rest }: LinkProps & { quiet?: boolean }) {
  return <Link data-quiet={quiet || undefined} {...rest} />;
}
export function MoreLink(props: LinkProps) {
  return (
    <Link {...props} className="admin-more">
      {props.children}
      <ArrowRight size={16} aria-hidden />
    </Link>
  );
}
interface PanelProps extends Content {
  title: string;
  icon?: ReactNode;
  count?: number;
  actions?: ReactNode;
  flush?: boolean;
}
export function Panel({ title, icon, count, actions, flush, children }: PanelProps) {
  return (
    <Card padding={flush ? 'none' : undefined} className="admin-panel">
      <header>
        {icon}
        <h2>{title}</h2>
        {count != null && <span>{count}</span>}
        {actions}
      </header>
      {children}
    </Card>
  );
}

const units = [
  ['year', 31536000],
  ['month', 2592000],
  ['week', 604800],
  ['day', 86400],
  ['hour', 3600],
  ['minute', 60],
  ['second', 1],
] as const;

export function TimeAgo({ at }: { at: string | null }) {
  const { lang } = useLanguage();
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!at) return;
    const timer = window.setInterval(() => setNow(Date.now()), 15000);
    return () => window.clearInterval(timer);
  }, [at]);
  if (!at) return <>—</>;
  const date = new Date(at);
  if (!Number.isFinite(date.getTime())) return <>{at}</>;
  const seconds = (date.getTime() - now) / 1000;
  const [unit, length] = units.find(([, size]) => Math.abs(seconds) >= size) ?? ['second', 1];
  const locale = LOCALES[lang];
  const text = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' }).format(Math.round(seconds / length), unit);
  return (
    <time dateTime={at} title={date.toLocaleString(locale)}>
      {text}
    </time>
  );
}

interface Question {
  title: string;
  body: string;
  confirmLabel: string;
  danger?: boolean;
}
type Ask = (question: Question) => Promise<boolean>;
const Confirmation = createContext<Ask | null>(null);
export function useConfirm() {
  const ask = useContext(Confirmation);
  if (!ask) throw new Error('ConfirmProvider is missing');
  return ask;
}
export function ConfirmProvider({ children }: Content) {
  const { t } = useKitText();
  const [question, setQuestion] = useState<Question | null>(null);
  const pending = useRef<((answer: boolean) => void) | null>(null);
  const ask = useCallback<Ask>(
    (next) =>
      new Promise((resolve) => {
        pending.current?.(false);
        pending.current = resolve;
        setQuestion(next);
      }),
    [],
  );
  useEffect(() => () => pending.current?.(false), []);
  function answer(yes: boolean) {
    pending.current?.(yes);
    pending.current = null;
    setQuestion(null);
  }
  return (
    <Confirmation value={ask}>
      {children}
      {question && (
        <Dialog
          open
          title={question.title}
          size="sm"
          closeLabel={t('common.close')}
          onClose={() => answer(false)}
          footer={
            <>
              <Button onClick={() => answer(false)}>{t('common.cancel')}</Button>
              <Button variant={question.danger ? 'danger' : 'primary'} onClick={() => answer(true)}>
                {question.confirmLabel}
              </Button>
            </>
          }
        >
          {question.body}
        </Dialog>
      )}
    </Confirmation>
  );
}

export interface Brand {
  logo: string;
  name: string;
  home: string;
}
interface FrameProps extends Content {
  page: string;
  brand: Brand;
  sidebar: ReactNode;
  overlays: ReactNode;
  onSearch: () => void;
}

export function AppFrame({ page, brand, sidebar, overlays, onSearch, children }: FrameProps) {
  const { t } = useKitText();
  const { pathname } = useLocation();
  const [open, setOpen] = useState(false);
  const narrow = useMediaQuery('(max-width: 840px)');
  const main = useRef<HTMLElement>(null);
  useEffect(() => {
    setOpen(false);
    if (main.current) main.current.scrollTop = 0;
  }, [pathname, narrow]);
  return (
    <div className="admin-frame">
      {narrow ? (
        <div className="admin-mobile">
          <IconButton label={t('nav.menu')} icon={<Menu />} onClick={() => setOpen(true)} />
          <Link to={brand.home}>{brand.name}</Link>
          <IconButton label={t('nav.search')} icon={<Search />} onClick={onSearch} />
          <Drawer open={open} onClose={() => setOpen(false)} title={t('nav.menu')} closeLabel={t('common.close')}>
            <div
              onClick={(event) => {
                if ((event.target as Element).closest('a,button')) setOpen(false);
              }}
            >
              {sidebar}
            </div>
          </Drawer>
        </div>
      ) : (
        sidebar
      )}
      <main ref={main} data-page={page}>
        {children}
      </main>
      {overlays}
    </div>
  );
}

interface Destination {
  id: string;
  label: string;
  icon: ReactNode;
  href: string;
}
interface SidebarProps {
  brand: Brand;
  sections: { id: string; title: string; items: Destination[] }[];
  activeId?: string;
  user: { name: string };
  onSearch: () => void;
  onSignOut?: () => void;
}
const languages: Record<Lang, string> = {
  en: 'English',
  ko: '한국어',
  ja: '日本語',
  'zh-TW': '繁體中文',
  'zh-CN': '简体中文',
};
export function Sidebar({ brand, sections, activeId, user, onSearch, onSignOut }: SidebarProps) {
  const { t } = useKitText();
  const { lang, setLang } = useLanguage();
  const { theme, setTheme } = useTheme();
  return (
    <aside className="admin-sidebar">
      <Link className="admin-brand" to={brand.home}>
        <img src={brand.logo} width="32" height="32" alt="" />
        {brand.name}
      </Link>
      <button className="admin-search" type="button" onClick={onSearch}>
        <Search aria-hidden />
        {t('nav.search')}
        <kbd>⌘ K</kbd>
      </button>
      <nav aria-label={t('nav.menu')}>
        {sections.map((section) => (
          <section key={section.id}>
            <h2>{section.title}</h2>
            {section.items.map((item) => (
              <Link key={item.id} to={item.href} aria-current={activeId === item.id ? 'page' : undefined}>
                {item.icon}
                {item.label}
              </Link>
            ))}
          </section>
        ))}
      </nav>
      <footer>
        <label>
          <Languages aria-hidden />
          <select aria-label={t('common.language')} value={lang} onChange={(e) => setLang(e.target.value as Lang)}>
            {Object.entries(languages).map(([code, name]) => (
              <option key={code} value={code} lang={code}>
                {name}
              </option>
            ))}
          </select>
        </label>
        <label>
          <Monitor aria-hidden />
          <select aria-label={t('nav.theme')} value={theme} onChange={(e) => setTheme(e.target.value as Theme)}>
            {(['system', 'light', 'dark'] as const).map((value) => (
              <option key={value} value={value}>
                {t(`nav.${value}`)}
              </option>
            ))}
          </select>
        </label>
        <div>
          <strong>{user.name}</strong>
          {onSignOut && <IconButton label={t('nav.signOut')} icon={<LogOut />} onClick={onSignOut} />}
        </div>
      </footer>
    </aside>
  );
}

export function usePaletteKeys(setOpen: (open: boolean) => void) {
  useEffect(() => {
    function key(event: KeyboardEvent) {
      if ((!event.metaKey && !event.ctrlKey) || event.key.toLowerCase() !== 'k' || event.isComposing) return;
      if (document.querySelector('dialog[open]')) return;
      event.preventDefault();
      setOpen(true);
    }
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, [setOpen]);
}

export interface PaletteTools {
  query: string;
  go: (destination: string) => () => void;
}
interface SearchProps {
  open: boolean;
  onClose: () => void;
  pages: (Destination & { keywords: string[] })[];
  actions: (tools: PaletteTools) => ReactNode;
  children: (tools: PaletteTools) => ReactNode;
  onSignOut?: () => void;
}

export function CommandPalette({ open, onClose, pages, actions, children, onSignOut }: SearchProps) {
  const { t } = useKitText();
  const navigate = useNavigate();
  const [query, setQuery] = useState('');
  useEffect(() => {
    if (!open) setQuery('');
  }, [open]);
  if (!open) return null;
  const go = (to: string) => () => {
    onClose();
    void navigate(to);
  };
  const tools = { go, query };
  return (
    <Dialog open title={t('nav.search')} onClose={onClose} closeLabel={t('common.close')}>
      <Command loop label={t('nav.search')} className="admin-palette">
        <Command.Input autoFocus placeholder={t('nav.search')} value={query} onValueChange={setQuery} />
        <Command.List>
          <Command.Empty>{t('nav.noResults')}</Command.Empty>
          {pages.map((page) => (
            <CommandItem
              key={page.href}
              value={'page ' + page.href}
              keywords={[page.label, ...page.keywords]}
              icon={page.icon}
              title={page.label}
              onSelect={go(page.href)}
            />
          ))}
          {actions(tools)}
          {children(tools)}
          {onSignOut && (
            <CommandItem
              value="sign-out"
              keywords={[t('nav.signOut')]}
              icon={<LogOut />}
              title={t('nav.signOut')}
              onSelect={() => {
                onClose();
                onSignOut();
              }}
            />
          )}
        </Command.List>
      </Command>
    </Dialog>
  );
}
