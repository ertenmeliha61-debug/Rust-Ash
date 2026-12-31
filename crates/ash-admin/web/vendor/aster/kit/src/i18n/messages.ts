import { useMemo } from 'react';

import { useLanguage } from './LanguageProvider';
import { interpolate, type Lang, LANGS, type Params } from './lang';

/** A translator bound to one language. */
export interface Translator<K extends string = string> {
  lang: Lang;
  /** Translates a key known at compile time. */
  t: (key: K, params?: Params) => string;
  /** Translates a key built at run time (`error.${code}`); the fallback, or the key, when there is none. */
  tx: (key: string, params?: Params, fallback?: string) => string;
  /** Translates a state the API reports ("awaiting_approval", as `state.<name>`); an unknown one is shown as it is. */
  tState: (state: string | undefined) => string;
}

/**
 * The words of an application or a package: English, and the other
 * languages with exactly the same keys (the compiler checks it). A language
 * left out is shown in English.
 */
export type Dictionary<M extends Record<string, string>> = { en: M } & {
  [L in Exclude<Lang, 'en'>]?: Record<keyof M, string>;
};

export interface Messages<K extends string> {
  /** Every language's table; a language the dictionary left out has English's. */
  dict: Record<Lang, Record<K, string>>;
  /** A translator for one language, outside React (a test, a formatter). */
  translator: (lang: Lang) => Translator<K>;
  /** The translator of the language shown, and how to change it: `const { t } = useMessages()`. */
  useMessages: () => Translator<K> & { setLang: (lang: Lang) => void };
}

/**
 * defineMessages makes the typed translator of a set of messages:
 *
 *   // src/messages/index.ts
 *   export const { useMessages } = defineMessages({ en, 'zh-TW': zhTW });
 *   // a component
 *   const { t } = useMessages();
 *   t('orders.title')            // a key that does not exist does not compile
 *
 * Every set reads the language from the one <LanguageProvider>.
 */
export function defineMessages<M extends Record<string, string>>(
  dictionary: Dictionary<M>,
): Messages<keyof M & string> {
  type K = keyof M & string;
  const dict = Object.fromEntries(LANGS.map((l) => [l, dictionary[l] ?? dictionary.en])) as Record<
    Lang,
    Record<K, string>
  >;
  const base = dictionary.en as Record<string, string>;
  const made = new Map<Lang, Translator<K>>();
  const translator = (lang: Lang): Translator<K> => {
    const known = made.get(lang);
    if (known) return known;
    const table = dict[lang] as Record<string, string>;
    const tx: Translator['tx'] = (key, params, fallback) =>
      interpolate(table[key] ?? base[key] ?? fallback ?? key, params);
    const next: Translator<K> = {
      lang,
      t: (key, params) => tx(key, params),
      tx,
      tState: (state) =>
        state
          ? tx(`state.${state}`, undefined, state.replace(/_/g, ' '))
          : tx('state.unknown', undefined, '—'),
    };
    made.set(lang, next);
    return next;
  };
  const useMessages = () => {
    const { lang, setLang } = useLanguage();
    return useMemo(() => ({ ...translator(lang), setLang }), [lang, setLang]);
  };
  return { dict, translator, useMessages };
}
