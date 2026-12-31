import { CornerDownLeft, Languages, LogOut, Moon, Sun } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useNavigate } from 'react-router';

import { CommandGroup, CommandHint, CommandItem, CommandMenu, Kbd } from '@aster/ui';

import { useHotkey } from '../hooks/useHotkey';
import { useMediaQuery } from '../hooks/useMediaQuery';
import { LANG_NAMES, LANGS, useLanguage } from '../i18n';
import { useTheme } from '../preferences';
import { useKitText } from '../text';
import styles from './CommandPalette.module.css';

const TOUCH = '(hover: none) and (pointer: coarse)';

/** A page the palette leads to. */
export interface PalettePage {
  /** Its name in addresses and tests: what the palette finds it by, with its label. */
  id: string;
  label: string;
  icon?: ReactNode;
  href: string;
  keywords?: readonly string[];
}

/** What the application's own groups and actions get from the palette. */
export interface PaletteTools {
  /** What is typed: a group shows how many it holds only while nothing is. */
  query: string;
  /** Closes the palette, then does it. */
  run: (fn: () => void) => () => void;
  /** Closes the palette, then goes there. */
  go: (to: string) => () => void;
}

type Slot = ReactNode | ((tools: PaletteTools) => ReactNode);

export interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  /** The pages, as the navigation lists them: "Go to". */
  pages: readonly PalettePage[];
  /** The application's own groups (`CommandGroup`s of what can be found: orders, customers), after the pages. */
  children?: Slot;
  /** The application's own actions (`CommandItem`s), first among the actions. */
  actions?: Slot;
  /** More of them, after the theme and the language, before signing out. */
  moreActions?: Slot;
  onSignOut?: () => void;
  /** What the empty field says; the kit's "Search pages and actions…" without it. */
  placeholder?: string;
}

/**
 * ⌘K: every page, what the application adds, and what can be done from
 * anywhere (the theme, the language, signing out), by typing a few letters.
 */
export function CommandPalette({
  open,
  onClose,
  pages,
  children,
  actions,
  moreActions,
  onSignOut,
  placeholder,
}: CommandPaletteProps) {
  const { t } = useKitText();
  const { lang, setLang } = useLanguage();
  const navigate = useNavigate();
  const { theme, setTheme } = useTheme();
  // on a touch screen there are no arrow keys to press: no footer that names them
  const touch = useMediaQuery(TOUCH);
  const [query, setQuery] = useState('');
  const [wasOpen, setWasOpen] = useState(open);
  if (open !== wasOpen) {
    setWasOpen(open);
    setQuery(''); // every opening starts empty
  }

  const run = (fn: () => void) => () => {
    onClose();
    fn();
  };
  const go = (to: string) => run(() => void navigate(to));
  const tools: PaletteTools = { query, run, go };
  const slot = (s: Slot) => (typeof s === 'function' ? s(tools) : s);

  const nextLang = LANGS[(LANGS.indexOf(lang) + 1) % LANGS.length]!;

  return (
    <CommandMenu
      open={open}
      onClose={onClose}
      label={t('shell.commandMenu')}
      placeholder={placeholder ?? t('shell.searchPlaceholder')}
      query={query}
      onQueryChange={setQuery}
      empty={t('shell.noResults')}
      footer={
        touch ? undefined : (
          <span className={styles.keyHints}>
            <CommandHint
              keys={
                <>
                  <Kbd size="lg">↑</Kbd>
                  <Kbd size="lg">↓</Kbd>
                </>
              }
            >
              {t('shell.navigate')}
            </CommandHint>
            <CommandHint
              keys={
                <Kbd size="lg">
                  <CornerDownLeft size={12} />
                </Kbd>
              }
            >
              {t('shell.open')}
            </CommandHint>
          </span>
        )
      }
    >
      <CommandGroup heading={t('shell.goTo')}>
        {pages.map((p) => (
          <CommandItem
            key={p.id}
            value={`page ${p.id}`}
            keywords={[p.label, ...(p.keywords ?? [])]}
            icon={p.icon}
            title={p.label}
            onSelect={go(p.href)}
          />
        ))}
      </CommandGroup>

      {slot(children)}

      <CommandGroup heading={t('shell.actions')}>
        {slot(actions)}
        <CommandItem
          value="action theme"
          keywords={[t('shell.theme'), t('shell.themeDark'), t('shell.themeLight')]}
          icon={theme === 'light' ? <Moon /> : <Sun />}
          title={theme === 'light' ? t('shell.themeDark') : t('shell.themeLight')}
          onSelect={run(() => setTheme(theme === 'light' ? 'dark' : 'light'))}
        />
        <CommandItem
          value="action language"
          keywords={[t('common.language'), ...Object.values(LANG_NAMES)]}
          icon={<Languages />}
          title={LANG_NAMES[nextLang]}
          onSelect={run(() => setLang(nextLang))}
        />
        {slot(moreActions)}
        {onSignOut ? (
          <CommandItem
            value="action sign out"
            keywords={[t('login.signOut')]}
            icon={<LogOut />}
            title={t('login.signOut')}
            onSelect={run(onSignOut)}
          />
        ) : null}
      </CommandGroup>
    </CommandMenu>
  );
}

/**
 * The palette's keys: ⌘K (Ctrl K) opens and closes it; `/` opens it unless
 * the page has a search of its own bound to that key.
 *
 *   const [palette, setPalette] = useState(false);
 *   usePaletteKeys(setPalette);
 */
export function usePaletteKeys(setOpen: (next: (open: boolean) => boolean) => void): void {
  useHotkey({ key: 'k', mod: true }, () => setOpen((open) => !open));
  // '/' is the page's first (its own search): the palette takes it only when no page does
  useHotkey({ key: '/', fallback: true }, () => setOpen(() => true));
}
