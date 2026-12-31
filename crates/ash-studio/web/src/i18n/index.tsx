import { createContext, Fragment, useCallback, useContext, useLayoutEffect, useMemo, useState, type ReactNode } from 'react'
import type { Failure, Labels, Link, Text } from '../blueprint.ts'
import { isSameName } from '../lib/words.ts'
import { en, type Language, type UiKey } from './en.ts'
import { fill, sentence, type Piece, type Value } from './fill.ts'
import { ja } from './ja.ts'
import { ko } from './ko.ts'
import { zhCN } from './zh-CN.ts'
import { zhTW } from './zh-TW.ts'

const LANGUAGES = { ko, ja, en, 'zh-TW': zhTW, 'zh-CN': zhCN } satisfies Record<string, Language>
export type LanguageId = keyof typeof LANGUAGES

/** Each language is called what its speakers call it. */
export const LANGUAGE_NAMES: Record<LanguageId, string> = {
  ko: '한국어',
  ja: '日本語',
  en: 'English',
  'zh-TW': '繁體中文',
  'zh-CN': '简体中文',
}
const isKnown = (id: string | null): id is LanguageId => id !== null && Object.hasOwn(LANGUAGES, id)

/** The first language that somebody has asked their browser for, and that there is here. */
export function languageFor(wanted: readonly string[]): LanguageId {
  for (const tag of wanted) {
    const { language, script } = new Intl.Locale(tag).maximize()
    if (language === 'zh') return script === 'Hant' ? 'zh-TW' : 'zh-CN'
    if (isKnown(language)) return language
  }
  return 'en'
}

const KEY = 'ash-studio-language'

/** Browsers can forbid the storage. The choice is then only kept until the page is closed. */
function stored(): LanguageId {
  try {
    const choice = localStorage.getItem(KEY)
    if (isKnown(choice)) return choice
  } catch {
    // The browser knows as well.
  }
  return languageFor(navigator.languages)
}

/** What people call something, when there is a name in this language that says more than the one in the code. */
export function calledIn(language: LanguageId, name: string, labels: Labels): string | undefined {
  const label = labels[language]
  return label && !isSameName(name, label) ? label : undefined
}

type Values = Record<string, Value<ReactNode>>

function speak(id: LanguageId) {
  const language: Language = LANGUAGES[id]
  const plain = (pieces: Piece<unknown>[]) => pieces.map((piece) => (typeof piece === 'string' ? piece : String(piece.it))).join('')
  const nodes = (pieces: Piece<ReactNode>[]) =>
    pieces.map((piece, at) => {
      if (typeof piece === 'string') return piece
      return typeof piece.it === 'string' ? <code key={at}>{piece.it}</code> : <Fragment key={at}>{piece.it}</Fragment>
    })
  const t = (key: UiKey, values: Record<string, Value<string>> = {}) => plain(fill(language, language.ui[key], values))
  return {
    /** A text of the page. */
    t,
    /** What a step does with something else. */
    linked: (label: Link['label']) => (typeof label === 'string' ? t(`link.${label}`) : plain(sentence(language, label))),
    /** How a call ends. Extensions can have codes that nobody knows here. */
    ended: ({ code }: Pick<Failure, 'code'>) => (`code.${code}` in language.ui ? t(`code.${code}` as UiKey) : code),
    /** The same with names that look like code, and with elements in it. */
    rich: (key: UiKey, values: Values): ReactNode => nodes(fill(language, language.ui[key], values)),
    /** A text of the document. */
    say: (text: Text) => plain(sentence(language, text)),
    /** The same with names that look like code. */
    show: (text: Text): ReactNode => nodes(sentence(language, text)),
    /** See `calledIn`. */
    called: (name: string, labels: Labels) => calledIn(id, name, labels),
  }
}
export type Words = ReturnType<typeof speak>

const Current = createContext<Words & { language: LanguageId; choose: (language: LanguageId) => void }>({
  ...speak('en'),
  language: 'en',
  choose: () => {},
})

/** How the page speaks to people. */
export const useWords = () => useContext(Current)

/** In a language that is chosen elsewhere. */
export function Speaking({ language, choose = nobody, children }: { language: LanguageId; choose?: (language: LanguageId) => void; children: ReactNode }) {
  const value = useMemo(() => ({ ...speak(language), language, choose }), [language, choose])
  return <Current value={value}>{children}</Current>
}
const nobody = () => {}

/** For the page alone: the language of the browser, until somebody chooses another one. */
export function LanguageProvider({ children }: { children: ReactNode }) {
  const [language, setLanguage] = useState(stored)
  // Browsers choose fonts, line breaks and voices by it.
  useLayoutEffect(() => {
    document.documentElement.lang = language
  }, [language])
  const choose = useCallback((language: LanguageId) => {
    setLanguage(language)
    try {
      localStorage.setItem(KEY, language)
    } catch {
      // See `stored`.
    }
  }, [])
  return (
    <Speaking language={language} choose={choose}>
      {children}
    </Speaking>
  )
}
