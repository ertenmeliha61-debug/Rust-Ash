import { useLayoutEffect, useState } from 'react'
import { useMedia } from './media.ts'

export type ThemeChoice = 'system' | 'light' | 'dark'

const KEY = 'ash-studio-theme'

/** Browsers can forbid the storage. The choice is then only kept until the page is closed. */
function stored(): ThemeChoice {
  try {
    const choice = localStorage.getItem(KEY)
    return choice === 'light' || choice === 'dark' ? choice : 'system'
  } catch {
    return 'system'
  }
}

export function useTheme() {
  const [choice, setChoice] = useState(stored)
  const systemIsDark = useMedia('(prefers-color-scheme: dark)')
  const theme = choice === 'system' ? (systemIsDark ? 'dark' : 'light') : choice

  useLayoutEffect(() => {
    document.documentElement.dataset['theme'] = theme
  }, [theme])

  const choose = (choice: ThemeChoice) => {
    setChoice(choice)
    try {
      localStorage.setItem(KEY, choice)
    } catch {
      // See `stored`.
    }
  }
  return { theme, choice, choose } as const
}
