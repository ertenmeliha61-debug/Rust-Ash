import type { Field, Resource } from '../blueprint.ts'
import { useWords, type Words } from '../i18n/index.tsx'
import { usePage } from '../lib/page.tsx'
import { Outline } from '../logic/Outline.tsx'
import styles from './Inspector.module.css'
import { States } from './States.tsx'
import { Beside, Member, Section, SourceSection, Target, Title, type PanelProps } from './parts.tsx'

const factsOf = (field: Field, { t, say }: Words) => [
  field.primary_key && t('primary_key'),
  field.kind !== 'attribute' && t(field.kind),
  field.optional && field.kind === 'attribute' && t('optional'),
  field.default && t('by_default', { value: field.default }),
  ...field.constraints.map(say),
  !field.public && t('private'),
  field.sensitive && t('sensitive'),
]

export function ResourcePanel({ resource, ...panel }: { resource: Resource } & PanelProps) {
  const words = useWords()
  const { t, rich, called, say, show } = words
  const { besideResource } = usePage()
  const domain = resource.domain && panel.model.domains.get(resource.domain)?.name
  const actions = panel.model.actionsOf.get(resource.id) ?? []
  return (
    <>
      <Title kind={domain ? t('resource_of', { domain }) : t('resource')} labels={resource.labels}>{resource.name}</Title>
      <Beside>{besideResource?.(resource)}</Beside>
      {resource.description && <p>{resource.description}</p>}
      <p className={styles['quiet']}>
        {rich('kept_in', { place: resource.data_layer })}{' '}
        {resource.api_name ? rich('clients_call_it', { name: resource.api_name }) : t('clients_can_not_use')}
      </p>
      {resource.notes.map((note) => (
        <p key={say(note)}>{show(note)}</p>
      ))}

      {actions.length > 0 && (
        <Section title={t('actions')}>
          <ul className={styles['rows']}>
            {actions.map((action) => (
              <li key={action.id}>
                <Target kind="action" id={action.id} {...panel} />
              </li>
            ))}
          </ul>
        </Section>
      )}
      {resource.states.map((machine) => (
        <Section key={machine.field} title={t('states')}>
          <States machine={machine} model={panel.model} onOpen={(id) => panel.onNavigate({ view: 'action', id })} />
        </Section>
      ))}
      {resource.fields.length > 0 && (
        <Section title={t('fields')}>
          <ul className={styles['members']}>
            {resource.fields.map((field) => (
              <Member key={field.name} {...field} facts={factsOf(field, words)}>
                {field.logic.length > 0 && <Outline nodes={field.logic} {...panel} />}
              </Member>
            ))}
          </ul>
        </Section>
      )}
      {resource.relationships.length > 0 && (
        <Section title={t('relationships')}>
          <ul className={styles['members']}>
            {resource.relationships.map((relationship) => (
              <li key={relationship.name} className={styles['member']}>
                <code>{relationship.name}</code>
                <span className={styles['quiet']}>
                  {t(`relationship.${relationship.type}`)} <Target kind="resource" id={relationship.destination} {...panel} />
                </span>
                {called(relationship.name, relationship.labels) && <span className={styles['called']}>{called(relationship.name, relationship.labels)}</span>}
                {relationship.on && <code className={styles['expression']}>{relationship.on}</code>}
                {relationship.through && (
                  <p>
                    {rich('through', { name: { it: <Target kind="resource" id={relationship.through} {...panel} /> } })}
                  </p>
                )}
                {relationship.description && <p>{relationship.description}</p>}
              </li>
            ))}
          </ul>
        </Section>
      )}
      <SourceSection source={resource.source} />
    </>
  )
}
