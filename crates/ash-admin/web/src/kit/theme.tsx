import { createContext, type ReactNode, useContext, useLayoutEffect, useState } from 'react';
import { useMediaQuery } from './state';

export type Theme = 'system' | 'light' | 'dark';
const ThemeContext = createContext<{ theme: Theme; setTheme: (theme: Theme) => void } | null>(null);
const key = 'ash-admin.theme';

function initialTheme(): Theme {
  try {
    const saved = localStorage.getItem(key);
    if (saved === 'dark' || saved === 'light') return saved;
  } catch {
    // A blocked storage area still allows changing the current tab's theme.
  }
  return 'system';
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setTheme] = useState(initialTheme);
  const dark = useMediaQuery('(prefers-color-scheme: dark)');
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = theme === 'system' ? (dark ? 'dark' : 'light') : theme;
    try {
      localStorage.setItem(key, theme);
    } catch {
      /* The setting lasts for this session. */
    }
  }, [theme, dark]);
  return <ThemeContext value={{ theme, setTheme }}>{children}</ThemeContext>;
}
export function useTheme() {
  const settings = useContext(ThemeContext);
  if (!settings) throw new Error('ThemeProvider is missing');
  return settings;
}
