import { Panel } from '@xyflow/react'
import { useMemo, useState, type ReactNode } from 'react'
import type { Labels, Resource } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import { isInAdmin, mainEntry, type ViewProps } from '../lib/model.ts'
import { TypeMark } from '../panels/TypeMark.tsx'
import { ActionMark } from './ActionLink.tsx'
import { Canvas, readable } from './Canvas.tsx'
import { StartMark } from './StartMark.tsx'
import { callLabelId, callsOf, layoutMap, topicsOf, treeOf, type Topic } from './layout/map.ts'
import { UnseenMark } from './UnseenMark.tsx'
import { useSizes } from './useSizes.tsx'
import { useSelectable, useView, ViewContext } from './view.ts'
import styles from './MapView.module.css'

/** Everything a backend can do, from its domains to their actions. */
export function MapView(view: ViewProps) {
  const { model } = view
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set())
  const [toggled, setToggled] = useState<string | null>(null)

  const [tree, calls] = useMemo(() => [treeOf(model), callsOf(model)], [model])
  const elements = useMemo(() => {
    const toggle = (id: string) => {
      setToggled(id)
      setCollapsed((all) => (all.has(id) ? new Set([...all].filter((other) => other !== id)) : new Set([...all, id])))
    }
    const elements = new Map<string, ReactNode>()
    for (const topic of topicsOf(tree)) {
      elements.set(topic.id, <TopicNode topic={topic} open={!collapsed.has(topic.id)} onToggle={() => toggle(topic.id)} />)
    }
    for (const call of calls) if (call.signal) elements.set(callLabelId(call), <SignalLabel id={call.signal} />)
    return elements
  }, [tree, calls, collapsed])

  const { sizeOf, ruler } = useSizes(elements)
  const drawing = useMemo(() => layoutMap(tree, calls, collapsed, sizeOf), [tree, calls, collapsed, sizeOf])
  return (
    <ViewContext value={view}>
      {ruler}
      <Canvas drawing={drawing} elements={elements} start={readable} anchor={toggled}>
        <Legend />
      </Canvas>
    </ViewContext>
  )
}

function TopicNode({ topic, open, onToggle }: { topic: Topic; open: boolean; onToggle: () => void }) {
  switch (topic.kind) {
    case 'app':
      return <div className={styles['app']}>{topic.app.name}</div>
    case 'domain':
      return (
        <button type="button" className={styles['domain']} aria-expanded={open} title={topic.domain.description ?? undefined} onClick={onToggle}>
          <span className={styles['name']}>{topic.domain.name}</span>
          <Called {...topic.domain} />
          <span className={styles['count']}>{topic.inside.length}</span>
        </button>
      )
    case 'resource':
      return <ResourceNode resource={topic.resource} actions={topic.inside.length} open={open} onToggle={onToggle} />
    case 'action':
      return <ActionNode id={topic.action.id} />
  }
}

function ResourceNode({ resource: { id, name, labels }, actions, open, onToggle }: { resource: Resource; actions: number; open: boolean; onToggle: () => void }) {
  const { t } = useWords()
  const selectable = useSelectable({ kind: 'resource', id })
  return (
    <div className={styles['resource']}>
      <button {...selectable} className={styles['main']} title={name}>
        <span className={styles['name']}>{name}</span>
        <Called name={name} labels={labels} />
        <New id={id} />
      </button>
      {actions > 0 && (
        <button type="button" className={styles['toggle']} aria-expanded={open} aria-label={t('actions_of', { name })} onClick={onToggle}>
          <span className={styles['count']}>{actions}</span>
        </button>
      )}
    </div>
  )
}

function ActionNode({ id }: { id: string }) {
  const { t, say } = useWords()
  const { model, onNavigate, selection } = useView()
  const action = model.actions.get(id)!
  const entry = mainEntry(action)
  return (
    <button
      type="button"
      className={styles['action']}
      aria-pressed={selection?.kind === 'action' && selection.id === id}
      title={action.description ?? undefined}
      onClick={() => onNavigate({ view: 'action', id })}
    >
      <ActionMark id={id} />
      <span className={styles['name']}>{action.name}</span>
      <Called {...action} />
      <New id={id} />
      <UnseenMark count={action.unseen} />
      <StartMark triggers={action.triggers} />
      {entry || !action.triggers.length ? (
        <code className={styles['entry']}>{entry ? `${entry.method} ${entry.target}` : t(isInAdmin(action) ? 'admin_pages' : 'internal')}</code>
      ) : (
        <span className={styles['entry']}>{action.triggers.map(({ title }) => say(title)).join(' · ')}</span>
      )}
    </button>
  )
}

/** The name for people, in the language of the page. */
function Called({ name: own, labels }: { name: string; labels: Labels }) {
  const name = useWords().called(own, labels)
  return name && <span className={styles['called']}>{name}</span>
}

function New({ id }: { id: string }) {
  const { t } = useWords()
  return useView().changed.has(id) && <span className={styles['new']}>{t('new_mark')}</span>
}

function SignalLabel({ id }: { id: string }) {
  const { t } = useWords()
  const selectable = useSelectable({ kind: 'signal', id })
  const name = useView().model.signals.get(id)?.name
  return (
    <button {...selectable} className={styles['signal']} title={t('a_signal')}>
      {name}
    </button>
  )
}

const TYPES = ['read', 'create', 'update', 'destroy', 'action'] as const

function Legend() {
  const { t } = useWords()
  return (
    <Panel position="bottom-left" className={styles['legend']!}>
      {TYPES.map((type) => (
        <span key={type}>
          <TypeMark type={type} />
          {t(`type.${type}`)}
        </span>
      ))}
      <span>
        <i data-line="hollow" />
        {t('legend_internal')}
      </span>
      <span>
        <i data-line="signal" />
        {t('legend_signal')}
      </span>
      <span>
        <i data-line="call" />
        {t('legend_reactor')}
      </span>
    </Panel>
  )
}
