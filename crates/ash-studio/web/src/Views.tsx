import { useEffect, useMemo, useState, type ReactNode } from 'react'
import styles from './Views.module.css'
import { DataView, LogicView, MapView } from './canvas/index.ts'
import { FieldsView } from './fields/FieldsView.tsx'
import { useWords } from './i18n/index.tsx'
import type { Live } from './lib/live.ts'
import type { Model, Route, Selection, ViewProps } from './lib/model.ts'
import { RouteLink } from './lib/page.tsx'
import { selectedIn } from './lib/selected.ts'
import { Inspector } from './panels/Inspector.tsx'
import { RunsView } from './runs/RunsView.tsx'

type Props = { route: Route; live: Live } & Omit<ViewProps, 'changed'>

/** What a route shows, with the inspector for what is selected there and everything that is wrong. */
export function Views({ route, live: { connection, changed, onSeen }, ...view }: Props) {
  const { model, selection, onSelect } = view
  const selected = useMemo(() => selection && selectedIn(model, selection), [model, selection])

  const openedId = selection?.kind === 'resource' ? selection.id : route.view === 'action' ? route.id : undefined
  useEffect(() => {
    if (openedId && changed.has(openedId)) onSeen(openedId)
  }, [openedId, changed, onSeen])

  return (
    <div className={styles['views']}>
      {connection.state === 'failed' && <p className={styles['problem']}><Failed {...connection} /></p>}
      <Problems model={model} />
      <div className={styles['canvas']}>
        <Canvas route={route} {...view} changed={changed} />
        {selected && <Inspector selected={selected} onClose={() => onSelect(null)} {...view} />}
      </div>
    </div>
  )
}

/** What is selected belongs to a route, and is forgotten with it. */
export function useSelection(route: Route) {
  const place = JSON.stringify(route)
  const [selection, setSelection] = useState<Selection | null>(null)
  const [owner, setOwner] = useState(place)
  if (owner !== place) {
    setOwner(place)
    setSelection(null)
  }
  return [selection, setSelection] as const
}

/** Before the first blueprint. Most of the time it is over before there is anything to read. */
export function Beginning({ connection }: Pick<Live, 'connection'>) {
  const { t } = useWords()
  const [isLate, setIsLate] = useState(false)
  useEffect(() => {
    const timer = setTimeout(() => setIsLate(true), 300)
    return () => clearTimeout(timer)
  }, [])
  if (connection.state === 'failed') {
    return (
      <Message>
        <Failed {...connection} />
      </Message>
    )
  }
  return <Message>{isLate && t(connection.state === 'waiting' ? 'waiting' : 'reading')}</Message>
}

const Failed = ({ problem, url }: Extract<Live['connection'], { state: 'failed' }>) => useWords().rich(problem, { url })

const Message = ({ children }: { children: ReactNode }) => (
  <div className={styles['message']} role="status">
    {children && <div>{children}</div>}
  </div>
)

function Canvas({ route, ...view }: { route: Route } & ViewProps) {
  const { t, rich } = useWords()
  if (route.view === 'data') return <DataView {...view} />
  if (route.view === 'runs') return <RunsView model={view.model} />
  if (route.view === 'action') {
    const action = view.model.actions.get(route.id)
    if (action && route.tab === 'fields') return <FieldsView key={action.id} action={action} model={view.model} />
    if (action) return <LogicView key={action.id} action={action} {...view} />
    return (
      <Message>
        {rich('gone', { id: route.id })} <RouteLink route={{ view: 'map' }}>{t('to_map')}</RouteLink>
      </Message>
    )
  }
  if (!view.model.blueprint.actions.length) {
    return <Message>{t('no_actions')}</Message>
  }
  return <MapView {...view} />
}

/** Mistakes in the definitions, which otherwise only show when somebody calls an action. What could not be followed is marked where it is. */
function Problems({ model }: { model: Model }) {
  const { t, show, say } = useWords()
  const mistakes = model.blueprint.problems.filter(({ kind }) => kind === 'mistake')
  if (!mistakes.length) return null
  return (
    <details className={styles['problem']}>
      <summary>{mistakes.length === 1 ? t('one_mistake') : t('mistakes', { count: mistakes.length })}</summary>
      <ul>
        {mistakes.map(({ resource, message }) => (
          <li key={`${resource} ${say(message)}`}>
            {resource && <strong>{model.resources.get(resource)?.name ?? resource}</strong>}
            {typeof message === 'string' ? <pre>{message}</pre> : <p>{show(message)}</p>}
          </li>
        ))}
      </ul>
    </details>
  )
}
