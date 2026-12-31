import { type QueryKey, useMutation, useQueryClient } from '@tanstack/react-query';
import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
} from 'react';

import { useToast } from '../ui/common';

export const LOCALES = { en: 'en-US', ko: 'ko-KR', ja: 'ja-JP', 'zh-TW': 'zh-TW', 'zh-CN': 'zh-CN' } as const;
export type Lang = keyof typeof LOCALES;

const preference = 'ash-admin.language';
const Language = createContext<{ lang: Lang; setLang: (lang: Lang) => void } | null>(null);

function initialLanguage(): Lang {
  try {
    const saved = localStorage.getItem(preference);
    if (saved && Object.hasOwn(LOCALES, saved)) return saved as Lang;
  } catch {
    // Storage may be disabled even when the browser exposes localStorage.
  }
  if (typeof navigator !== 'undefined') {
    for (const tag of navigator.languages ?? [navigator.language]) {
      const [language, ...parts] = tag.toLowerCase().split('-');
      if (language === 'en' || language === 'ko' || language === 'ja') return language;
      if (language === 'zh') {
        if (parts.includes('hans')) return 'zh-CN';
        return parts.some((part) => ['hant', 'tw', 'hk', 'mo'].includes(part)) ? 'zh-TW' : 'zh-CN';
      }
    }
  }
  return 'en';
}

export function LanguageProvider({ lang: initial, children }: { lang?: Lang; children: ReactNode }) {
  const [lang, select] = useState<Lang>(() => initial ?? initialLanguage());
  const setLang = useCallback((next: Lang) => {
    select(next);
    try {
      localStorage.setItem(preference, next);
    } catch {
      // Keep this session's selection in memory.
    }
  }, []);
  useEffect(() => {
    const root = document.documentElement;
    const previous = root.lang;
    root.lang = lang;
    return () => {
      root.lang = previous;
    };
  }, [lang]);
  const value = useMemo(() => ({ lang, setLang }), [lang, setLang]);
  return <Language value={value}>{children}</Language>;
}

export function useLanguage() {
  const language = useContext(Language);
  if (!language) throw new Error('LanguageProvider is missing');
  return language;
}

export function defineMessages<Key extends string>(messages: Record<Lang, Record<Key, string>>) {
  function useMessages() {
    const { lang } = useLanguage();
    const t = useCallback(
      (key: Key, params?: Record<string, string | number>) =>
        messages[lang][key].replace(/\{(\w+)\}/g, (match: string, name: string) =>
          params && Object.hasOwn(params, name) ? String(params[name]) : match,
        ),
      [lang],
    );
    return { lang, t };
  }
  return { useMessages };
}

export const useKitText = defineMessages({
  en: {
    'common.close': 'Close',
    'common.cancel': 'Cancel',
    'common.confirm': 'Confirm',
    'common.loading': 'Loading…',
    'common.language': 'Language',
    'nav.menu': 'Menu',
    'nav.search': 'Search',
    'nav.signOut': 'Sign out',
    'nav.theme': 'Theme',
    'nav.light': 'Light',
    'nav.dark': 'Dark',
    'nav.system': 'Use system theme',
    'nav.notFound': 'Page not found',
    'nav.noResults': 'No matches',
  },
  ko: {
    'common.close': '닫기',
    'common.cancel': '취소',
    'common.confirm': '확인',
    'common.loading': '불러오는 중…',
    'common.language': '언어',
    'nav.menu': '메뉴',
    'nav.search': '검색',
    'nav.signOut': '로그아웃',
    'nav.theme': '테마',
    'nav.light': '라이트 모드',
    'nav.dark': '다크 모드',
    'nav.system': '시스템 설정 따르기',
    'nav.notFound': '페이지를 찾을 수 없습니다',
    'nav.noResults': '검색 결과가 없습니다',
  },
  ja: {
    'common.close': '閉じる',
    'common.cancel': 'キャンセル',
    'common.confirm': '確認',
    'common.loading': '読み込み中…',
    'common.language': '言語',
    'nav.menu': 'メニュー',
    'nav.search': '検索',
    'nav.signOut': 'ログアウト',
    'nav.theme': 'テーマ',
    'nav.light': 'ライト',
    'nav.dark': 'ダーク',
    'nav.system': 'システム設定に合わせる',
    'nav.notFound': 'ページが見つかりません',
    'nav.noResults': '該当する項目がありません',
  },
  'zh-TW': {
    'common.close': '關閉',
    'common.cancel': '取消',
    'common.confirm': '確認',
    'common.loading': '載入中…',
    'common.language': '語言',
    'nav.menu': '選單',
    'nav.search': '搜尋',
    'nav.signOut': '登出',
    'nav.theme': '主題',
    'nav.light': '淺色',
    'nav.dark': '深色',
    'nav.system': '跟隨系統設定',
    'nav.notFound': '找不到這個頁面',
    'nav.noResults': '找不到符合的項目',
  },
  'zh-CN': {
    'common.close': '关闭',
    'common.cancel': '取消',
    'common.confirm': '确认',
    'common.loading': '加载中…',
    'common.language': '语言',
    'nav.menu': '菜单',
    'nav.search': '搜索',
    'nav.signOut': '退出登录',
    'nav.theme': '主题',
    'nav.light': '浅色',
    'nav.dark': '深色',
    'nav.system': '跟随系统设置',
    'nav.notFound': '找不到此页面',
    'nav.noResults': '没有匹配项',
  },
}).useMessages;

export const COMPACT = '(max-width: 1024px)';

export function useMediaQuery(query: string) {
  const media = useMemo(() => (typeof window !== 'undefined' ? window.matchMedia?.(query) : undefined), [query]);
  const subscribe = useCallback(
    (notify: () => void) => {
      media?.addEventListener('change', notify);
      return () => media?.removeEventListener('change', notify);
    },
    [media],
  );
  return useSyncExternalStore(
    subscribe,
    () => media?.matches ?? false,
    () => false,
  );
}

interface ActionOptions<Input, Output> {
  success: (data: Output, input: Input) => string;
  error: (error: unknown) => string;
  invalidate: readonly QueryKey[];
  invalidateOnError?: boolean;
  onDone?: () => void;
}

export function useAction<Input, Output>(
  action: (input: Input) => Promise<Output>,
  options: ActionOptions<Input, Output>,
) {
  const client = useQueryClient();
  const toast = useToast();
  const refresh = () => Promise.all(options.invalidate.map((queryKey) => client.invalidateQueries({ queryKey })));
  return useMutation({
    mutationFn: action,
    onSuccess: async (data, input) => {
      toast.ok(options.success(data, input));
      options.onDone?.();
      await refresh();
    },
    onError: async (error) => {
      toast.error(options.error(error));
      if (options.invalidateOnError) await refresh();
    },
  });
}
