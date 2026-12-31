import { useEffect, useMemo, useRef, useState } from 'react'
import styles from './App.module.css'
import { useWords } from './i18n/index.tsx'
import { blueprintUrl, useLive, type Live } from './lib/live.ts'
import { useMedia } from './lib/media.ts'
import { modelOf, type Model } from './lib/model.ts'
import { folderOf } from './lib/page.tsx'
import { navigate, useRoute } from './lib/route.ts'
import { startsLater, useHasQueue } from './lib/runs.ts'
import { useTheme } from './lib/theme.ts'
import { Icon } from './panels/Icon.tsx'
import { Sidebar } from './panels/Sidebar.tsx'
import { Beginning, useSelection, Views } from './Views.tsx'

/** Ash Studio alone. Inside of another page, it is `StudioView` in `embed.tsx`. */
export function App() {
  const live = useLive(blueprintUrl(folderOf(location.pathname)))
  const theme = useTheme()
  const model = useMemo(() => live.blueprint && modelOf(live.blueprint), [live.blueprint])
  return model ? <Studio model={model} live={live} {...theme} /> : <Beginning connection={live.connection} />
}

type StudioProps = { model: Model; live: Live } & ReturnType<typeof useTheme>

function Studio({ model, live, theme, choice, choose }: StudioProps) {
  const { t } = useWords()
  const route = useRoute()
  const isSmall = useMedia('(max-width: 899px)')
  const [drawerIsOpen, setDrawerIsOpen] = useState(false)
  const searchRef = useRef<HTMLInputElement>(null)
  const sideRef = useRef<HTMLDivElement>(null)
  const [selection, setSelection] = useSelection(route)
  const action = route.view === 'action' ? model.actions.get(route.id) : undefined
  const { app } = model.blueprint
  const hasRuns = useHasQueue(folderOf(location.pathname), useMemo(() => startsLater(model), [model]))

  const resource = action && model.resources.get(action.resource)
  const place = action ? `${resource?.name}.${action.name}` : route.view === 'data' ? t('data_model') : route.view === 'runs' ? t('runs') : null
  useEffect(() => {
    document.title = [place, app.name, 'Ash Studio'].filter(Boolean).join(' · ')
  }, [place, app.name])

  useEffect(() => setDrawerIsOpen(false), [route, selection])
  useEffect(() => {
    if (drawerIsOpen) sideRef.current?.focus()
  }, [drawerIsOpen])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return
      const isTyping = event.target instanceof HTMLElement && event.target.matches('input:not([type=checkbox]), textarea')
      const isSearch = event.key === '/' ? !isTyping : event.key.toLowerCase() === 'k' && (event.metaKey || event.ctrlKey)
      if (isSearch) {
        event.preventDefault()
        setDrawerIsOpen(isSmall)
        // The drawer can not have the focus before it is open.
        requestAnimationFrame(() => searchRef.current?.select())
      } else if (event.key === 'Escape') {
        if (drawerIsOpen && isSmall) setDrawerIsOpen(false)
        else setSelection(null)
      }
    }
    addEventListener('keydown', onKeyDown)
    return () => removeEventListener('keydown', onKeyDown)
  }, [drawerIsOpen, isSmall, setSelection])

  const panel = { model, selection, onSelect: setSelection, onNavigate: navigate }
  return (
    <div className={styles['studio']}>
      {isSmall && (
        <header className={styles['bar']}>
          <button type="button" aria-label={t('open_list')} aria-expanded={drawerIsOpen} onClick={() => setDrawerIsOpen(true)}>
            <Icon name="menu" />
          </button>
          {/* The list, which shows where one is, is closed. */}
          <strong>{place ?? app.name}</strong>
        </header>
      )}
      {isSmall && drawerIsOpen && <div className={styles['shade']} onClick={() => setDrawerIsOpen(false)} />}
      <div ref={sideRef} className={styles['side']} data-open={drawerIsOpen} tabIndex={-1} inert={isSmall && !drawerIsOpen}>
        <Sidebar
          {...panel}
          route={route}
          hasRuns={hasRuns}
          changed={live.changed}
          themeChoice={choice}
          onTheme={choose}
          searchRef={searchRef}
        />
      </div>
      <main className={styles['main']} inert={isSmall && drawerIsOpen}>
        {/* The list shows which action it is, so this is only for those who listen to the page. */}
        {action && <h1 className={styles['unseen']}>{action.name}</h1>}
        <Views route={route} live={live} theme={theme} {...panel} />
      </main>
    </div>
  )
}
