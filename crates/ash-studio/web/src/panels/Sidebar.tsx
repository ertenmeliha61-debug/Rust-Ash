import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from 'react'
import type { Action, Labels, Resource } from '../blueprint.ts'
import { LANGUAGE_NAMES, useWords, type LanguageId } from '../i18n/index.tsx'
import { isExposed, isInternal, mainEntry, type Model, type Route, type Selection } from '../lib/model.ts'
import { hashOf } from '../lib/route.ts'
import { search } from '../lib/search.ts'
import type { ThemeChoice } from '../lib/theme.ts'
import { StartMark } from '../canvas/StartMark.tsx'
import { UnseenMark } from '../canvas/UnseenMark.tsx'
import { Icon } from './Icon.tsx'
import styles from './Sidebar.module.css'
import { TypeMark } from './TypeMark.tsx'

interface Props {
  model: Model
  route: Route
  selection: Selection | null
  changed: ReadonlySet<string>
  themeChoice: ThemeChoice
  searchRef: RefObject<HTMLInputElement | null>
  onTheme: (choice: ThemeChoice) => void
  onNavigate: (route: Route) => void
  onSelect: (selection: Selection) => void
  /** Whether anything can run by itself or later. */
  hasRuns: boolean
}

export function Sidebar(props: Props) {
  const { model, route, themeChoice, searchRef, onNavigate } = props
  const { app } = model.blueprint
  const { t } = useWords()
  const [text, setText] = useState('')
  const [onlyExposed, setOnlyExposed] = useState(false)
  const [at, setAt] = useState(0)
  const hits = useMemo(
    () => (text.trim() ? search(model, text, onlyExposed) : null),
    [model, text, onlyExposed],
  )

  const open = (action: Action) => {
    setText('')
    onNavigate({ view: 'action', id: action.id })
  }
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return
    const last = (hits?.length ?? 0) - 1
    const hit = hits?.[at]
    if (event.key === 'ArrowDown') setAt(Math.min(at + 1, last))
    else if (event.key === 'ArrowUp') setAt(Math.max(at - 1, 0))
    else if (event.key === 'Enter' && hit) open(hit.action)
    else if (event.key === 'Escape') {
      if (text) setText('')
      else event.currentTarget.blur()
    } else return
    event.preventDefault()
  }

  return (
    <div className={styles['sidebar']}>
      <header className={styles['app']}>
        <strong>{app.name}</strong>
        {app.version && <span>{app.version}</span>}
      </header>

      <nav className={styles['views']} aria-label={t('views')}>
        <a href={hashOf({ view: 'map' })} aria-current={route.view === 'map' ? 'page' : undefined}>
          {t('map')}
        </a>
        <a href={hashOf({ view: 'data' })} aria-current={route.view === 'data' ? 'page' : undefined}>
          {t('data_model')}
        </a>
        {props.hasRuns && (
          <a href={hashOf({ view: 'runs' })} aria-current={route.view === 'runs' ? 'page' : undefined}>
            {t('runs')}
          </a>
        )}
      </nav>

      <div className={styles['search']}>
        <Icon name="search" />
        <input
          ref={searchRef}
          type="text"
          role="combobox"
          aria-label={t('search_actions')}
          aria-expanded={!!hits}
          aria-controls="hits"
          aria-activedescendant={hits?.[at] ? `hit-${at}` : undefined}
          placeholder={t('search_actions')}
          autoComplete="off"
          spellCheck={false}
          value={text}
          onChange={(event) => {
            setText(event.target.value)
            setAt(0)
          }}
          onKeyDown={onKeyDown}
        />
        {!text && <kbd>/</kbd>}
      </div>
      <label className={styles['filter']}>
        <input type="checkbox" checked={onlyExposed} onChange={(event) => setOnlyExposed(event.target.checked)} />
        {t('only_exposed')}
      </label>

      <div className={styles['list']}>
        {hits ? (
          <Hits hits={hits} at={at} model={model} onOpen={open} />
        ) : (
          <Tree {...props} onlyExposed={onlyExposed} />
        )}
      </div>

      <footer className={styles['footer']}>
        <LanguageSwitch />
        <ThemeSwitch choice={themeChoice} onChoose={props.onTheme} />
      </footer>
    </div>
  )
}

/** The name for people, in the language of the page. */
function Called({ name: own, labels }: { name: string; labels: Labels }) {
  const name = useWords().called(own, labels)
  return name && <span className={styles['called']} title={name}>{name}</span>
}

function Hits(props: { hits: ReturnType<typeof search>; at: number; model: Model; onOpen: (action: Action) => void }) {
  const { hits, at, model, onOpen } = props
  const { t } = useWords()
  const current = useRef<HTMLLIElement>(null)
  useEffect(() => {
    current.current?.scrollIntoView({ block: 'nearest' })
  }, [at, hits])

  if (!hits.length) return <p className={styles['nothing']}>{t('nothing_found')}</p>
  return (
    <ul id="hits" role="listbox" aria-label={t('found_actions')}>
      {hits.map(({ action, entry }, index) => (
        <li
          key={action.id}
          id={`hit-${index}`}
          ref={index === at ? current : null}
          role="option"
          aria-selected={index === at}
          className={styles['hit']}
          onClick={() => onOpen(action)}
        >
          <TypeMark type={action.type} />
          <span className={styles['name']}>{action.name}</span>
          <Called {...action} />
          <UnseenMark count={action.unseen} short />
          <span className={styles['of']}>{model.resources.get(action.resource)?.name}</span>
          {entry && <code>{entry.target}</code>}
        </li>
      ))}
    </ul>
  )
}

interface Group {
  id: string
  name: string | null
  labels: Labels
  resources: { resource: Resource; actions: Action[] }[]
}

/** The resources by domain, and at the end those without one. */
function groupsOf(model: Model, onlyExposed: boolean): Group[] {
  const { domains, resources } = model.blueprint
  const groups = domains.map(({ id, name, labels, resources: ids }) => ({
    id,
    name,
    labels,
    resources: ids.flatMap((id) => model.resources.get(id) ?? []),
  }))
  const grouped = new Set(groups.flatMap((group) => group.resources))
  return [...groups, { id: '', name: null, labels: {}, resources: resources.filter((resource) => !grouped.has(resource)) }]
    .map((group) => ({
      ...group,
      resources: group.resources
        .map((resource) => ({
          resource,
          actions: (model.actionsOf.get(resource.id) ?? []).filter((action) => !onlyExposed || isExposed(action)),
        }))
        .filter(({ actions }) => !onlyExposed || actions.length),
    }))
    .filter((group) => group.resources.length)
}

function Tree({ model, route, selection, changed, onlyExposed, onSelect }: Props & { onlyExposed: boolean }) {
  const { t } = useWords()
  const groups = useMemo(() => groupsOf(model, onlyExposed), [model, onlyExposed])
  const currentId = route.view === 'action' ? route.id : null
  const current = useRef<HTMLAnchorElement>(null)
  useEffect(() => {
    current.current?.scrollIntoView({ block: 'nearest' })
  }, [currentId])

  return (
    <nav aria-label={t('actions')}>
      {groups.map((group) => (
        <section key={group.id} className={styles['domain']}>
          {group.name && (
            <h2>
              <span className={styles['name']}>{group.name}</span>
              <Called name={group.name} labels={group.labels} />
            </h2>
          )}
          {group.resources.map(({ resource, actions }) => (
            <div key={resource.id} className={styles['resource']}>
              <button
                type="button"
                aria-pressed={selection?.kind === 'resource' && selection.id === resource.id}
                onClick={() => onSelect({ kind: 'resource', id: resource.id })}
              >
                <span className={styles['name']}>{resource.name}</span>
                <Called {...resource} />
                {changed.has(resource.id) && <span className={styles['new']}>{t('new_mark')}</span>}
              </button>
              {actions.map((action) => (
                <a
                  key={action.id}
                  ref={action.id === currentId ? current : null}
                  href={hashOf({ view: 'action', id: action.id })}
                  aria-current={action.id === currentId ? 'page' : undefined}
                  data-internal={isInternal(action)}
                >
                  <TypeMark type={action.type} />
                  <span className={styles['name']}>{action.name}</span>
                  <Called {...action} />
                  {changed.has(action.id) && <span className={styles['new']}>{t('new_mark')}</span>}
                  <span className={styles['method']}>
                    <UnseenMark count={action.unseen} short />
                    <StartMark triggers={action.triggers} />
                    {mainEntry(action)?.method}
                  </span>
                </a>
              ))}
            </div>
          ))}
        </section>
      ))}
    </nav>
  )
}

const THEMES: ThemeChoice[] = ['system', 'light', 'dark']

/** The languages are written in themselves, so that everybody finds their own, whatever the page is in now. */
function LanguageSwitch() {
  const { t, language, choose } = useWords()
  return (
    <label className={styles['language']} title={t('language')}>
      <Icon name="language" />
      <select aria-label={t('language')} value={language} onChange={(event) => choose(event.target.value as LanguageId)}>
        {Object.entries(LANGUAGE_NAMES).map(([id, name]) => (
          <option key={id} value={id} lang={id}>
            {name}
          </option>
        ))}
      </select>
    </label>
  )
}

function ThemeSwitch({ choice, onChoose }: { choice: ThemeChoice; onChoose: (choice: ThemeChoice) => void }) {
  const { t } = useWords()
  return (
    <div className={styles['themes']} role="group" aria-label={t('theme')}>
      {THEMES.map((theme) => (
        <button
          key={theme}
          type="button"
          title={t(`theme_${theme}`)}
          aria-label={t(`theme_${theme}`)}
          aria-pressed={theme === choice}
          onClick={() => onChoose(theme)}
        >
          <Icon name={theme} />
        </button>
      ))}
    </div>
  )
}
