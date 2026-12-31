// The languages of an Aster back office: English (the default), Simplified
// Chinese, Traditional Chinese (Taiwan), Japanese and Korean.

export const LANGS = ['en', 'zh-CN', 'zh-TW', 'ja', 'ko'] as const;
export type Lang = (typeof LANGS)[number];
export const LANG_NAMES: Record<Lang, string> = {
  en: 'English',
  'zh-CN': '简体中文',
  'zh-TW': '繁體中文',
  ja: '日本語',
  ko: '한국어',
};
/** Where the chosen language is kept in the browser. */
export const LANG_KEY = 'aster.lang';

/** Chinese written in traditional characters: Taiwan, Hong Kong, Macau, or Hant. */
const TRADITIONAL = /^zh-(tw|hk|mo|hant)\b/;

export type Params = Record<string, string | number>;

/** pickLanguage chooses from the browser's languages, most preferred first. */
export function pickLanguage(preferred: readonly (string | undefined)[] = []): Lang {
  for (const raw of preferred) {
    const l = String(raw ?? '').toLowerCase();
    if (l.startsWith('ko')) return 'ko';
    if (l.startsWith('ja')) return 'ja';
    if (l.startsWith('zh')) return TRADITIONAL.test(l) ? 'zh-TW' : 'zh-CN';
    if (l.startsWith('en')) return 'en';
  }
  return 'en';
}

export function isLang(x: unknown): x is Lang {
  return typeof x === 'string' && (LANGS as readonly string[]).includes(x);
}

/** interpolate fills {name} placeholders; unknown ones stay as they are. */
export function interpolate(text: string, params: Params = {}): string {
  return text.replace(/\{(\w+)\}/g, (m, k: string) => (params[k] === undefined ? m : String(params[k])));
}

/** The BCP 47 locale for dates and numbers in a language (`Intl`, parts with a `locale` prop). */
export const LOCALES: Record<Lang, string> = {
  en: 'en-US',
  'zh-CN': 'zh-CN',
  'zh-TW': 'zh-TW',
  ja: 'ja-JP',
  ko: 'ko-KR',
};
