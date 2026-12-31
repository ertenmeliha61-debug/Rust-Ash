import { createContext, type ReactNode, use, useCallback, useEffect, useMemo, useState } from 'react';

import { isLang, LANG_KEY, type Lang, pickLanguage } from './lang';

interface LanguageValue {
  lang: Lang;
  setLang: (lang: Lang) => void;
}

const LanguageContext = createContext<LanguageValue | null>(null);

function initial(): Lang {
  try {
    const saved = localStorage.getItem(LANG_KEY);
    if (isLang(saved)) return saved;
  } catch {
    // no storage: the browser's languages decide
  }
  return pickLanguage(navigator.languages?.length ? navigator.languages : [navigator.language]);
}

/**
 * The language of the application: what the user chose in this browser, or
 * what the browser prefers. One provider at the application's root; every
 * set of messages (`defineMessages`) reads the language from it, so the
 * frame, the pages and the application's own words change together.
 * `lang` fixes the language (tests, a preview).
 */
export function LanguageProvider({ children, lang: fixed }: { children: ReactNode; lang?: Lang }) {
  const [lang, setLangState] = useState<Lang>(() => fixed ?? initial());
  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);
  const setLang = useCallback((next: Lang) => {
    setLangState(next);
    try {
      localStorage.setItem(LANG_KEY, next);
    } catch {
      // no storage: the choice lasts as long as the page
    }
  }, []);
  const value = useMemo(() => ({ lang, setLang }), [lang, setLang]);
  return <LanguageContext value={value}>{children}</LanguageContext>;
}

/** The language shown and how to change it: `const { lang, setLang } = useLanguage()`. */
export function useLanguage(): LanguageValue {
  const value = use(LanguageContext);
  if (!value) throw new Error('useLanguage needs a <LanguageProvider> above it');
  return value;
}
