import { useMemo, type ReactNode } from 'react'
import type { Field, Resource } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import type { ViewProps } from '../lib/model.ts'
import { Canvas, readable } from './Canvas.tsx'
import { Icon } from './Icon.tsx'
import { cardId, layoutData, relationsOf } from './layout/data.ts'
import { States } from '../panels/States.tsx'
import { UnseenMark } from './UnseenMark.tsx'
import { useSizes } from './useSizes.tsx'
import { useSelectable, useView, ViewContext } from './view.ts'
import styles from './DataView.module.css'

/** The resources with their fields, and how they belong together. */
export function DataView(view: ViewProps) {
  const { t } = useWords()
  const { resources } = view.model.blueprint
  const relations = useMemo(() => relationsOf(resources), [resources])
  const elements = useMemo(() => {
    const elements = new Map<string, ReactNode>()
    for (const resource of resources) elements.set(cardId(resource.id), <ResourceCard resource={resource} />)
    for (const { id, names } of relations) elements.set(id, <span className={styles['relation']}>{names.join(' · ')}</span>)
    return elements
  }, [resources, relations])
  const { sizeOf, ruler } = useSizes(elements)
  const drawing = useMemo(() => layoutData(resources, relations, sizeOf), [resources, relations, sizeOf])
  if (resources.length === 0) return <p className={styles['empty']}>{t('no_resources')}</p>
  return (
    <ViewContext value={view}>
      {ruler}
      <Canvas drawing={drawing} elements={elements} start={readable} />
    </ViewContext>
  )
}

function ResourceCard({ resource: { id, name, labels, domain, api_name, data_layer, fields, states, notes } }: { resource: Resource }) {
  const { t, called, say, show } = useWords()
  const { model, changed } = useView()
  const selectable = useSelectable({ kind: 'resource', id })
  const stored = fields.filter(({ kind }) => kind === 'attribute').sort((a, b) => Number(b.public) - Number(a.public))
  const computed = fields.filter(({ kind }) => kind !== 'attribute')
  return (
    <button {...selectable} className={styles['card']} aria-label={name}>
      <span className={styles['head']}>
        <span className={styles['name']}>{name}</span>
        {called(name, labels) && <span className={styles['about']}>{called(name, labels)}</span>}
        {changed.has(id) && <span className={styles['new']}>{t('new_mark')}</span>}
        <span className={styles['domain']}>{domain && model.domains.get(domain)?.name}</span>
      </span>
      <span className={styles['place']}>{[data_layer, api_name ?? t('internal')].join(' · ')}</span>
      <span className={styles['table']}>
        {stored.length > 0 && <Fields fields={stored} />}
        {computed.length > 0 && <Fields fields={computed} />}
      </span>
      {states.map((machine) => (
        <span key={machine.field} className={styles['part']}>
          <States machine={machine} model={model} />
        </span>
      ))}
      {notes.length > 0 && (
        <span className={styles['part']}>
          {notes.map((note) => (
            <span key={say(note)} className={styles['note']}>
              {show(note)}
            </span>
          ))}
        </span>
      )}
    </button>
  )
}

/** What each field is called in the language of the page, and what can be in it. */
function Fields({ fields }: { fields: Field[] }) {
  const { say, called } = useWords()
  return (
    <span className={styles['fields']}>
      {fields.map(({ name, type, primary_key, labels, constraints, description, expression, unseen, ...field }) => (
        <span key={name} className={styles['field']} data-private={!field.public || undefined}>
          <span className={styles['mark']}>{primary_key && <Icon name="key" />}</span>
          <code>{name}</code>
          <span className={styles['called']}>{called(name, labels)}</span>
          <span className={styles['type']}>{say(type)}</span>
          {constraints.length > 0 && <span className={styles['more']}>{constraints.map(say).join(' · ')}</span>}
          {description && <span className={styles['more']}>{description}</span>}
          {expression && <code className={styles['more']}>{expression}</code>}
          {unseen > 0 && (
            <span className={styles['unseen']}>
              <UnseenMark count={unseen} />
            </span>
          )}
        </span>
      ))}
    </span>
  )
}
