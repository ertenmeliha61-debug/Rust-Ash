import type { Action } from '../blueprint.ts'
import { inputFacts } from '../fields/lines.ts'
import { useWords } from '../i18n/index.tsx'
import { examplesOf } from '../lib/calls.ts'
import { isExposed } from '../lib/model.ts'
import { RouteLink, usePage } from '../lib/page.tsx'
import { PROTOCOL } from '../lib/words.ts'
import styles from './Inspector.module.css'
import { Beside, Code, Member, Section, SourceSection, Target, Title, type PanelProps } from './parts.tsx'
import { TypeMark } from './TypeMark.tsx'

export function ActionPanel({ action, ...panel }: { action: Action } & PanelProps) {
  const words = useWords()
  const { t, rich, say, show } = words
  const { besideAction } = usePage()
  const signals = panel.model.blueprint.signals.filter((signal) => signal.heard_by.some((heard) => heard.action === action.id))
  return (
    <>
      <Title
        kind={
          <>
            <TypeMark type={action.type} />
            {t('type_of_resource', { type: t(`type.${action.type}`), resource: panel.model.resources.get(action.resource)?.name ?? action.resource })}
          </>
        }
        labels={action.labels}
      >
        {action.name}
      </Title>
      <Beside>{besideAction?.(action)}</Beside>
      {action.description && <p>{action.description}</p>}
      {action.primary && <p className={styles['quiet']}>{t('is_primary')}</p>}

      <Section title={t('how_to_call')}>
        {!isExposed(action) && <p>{t('clients_can_not_call')}</p>}
        {action.triggers.map(({ name, title, code, timezone, condition }) => (
          <p key={name}>
            {show(title)} {code && <code className={styles['quiet']}>{[code, timezone].filter(Boolean).join(' ')}</code>}
            {condition && (
              <>
                <br />
                {rich('on_condition', { condition })}
              </>
            )}
          </p>
        ))}
        {action.entries.length > 0 && (
          <dl className={styles['entries']}>
            {action.entries.map((entry) => (
              <div key={`${entry.protocol} ${entry.method} ${entry.target}`}>
                <dt>{entry.protocol === 'admin' ? t('admin_pages') : PROTOCOL[entry.protocol]}</dt>
                <dd>
                  <code>
                    {entry.protocol !== 'admin' && <span className={styles['quiet']}>{entry.method} </span>}
                    {entry.target}
                  </code>
                  {entry.path && <span className={styles['quiet']}> {rich('at_path', { path: entry.path })}</span>}
                </dd>
              </div>
            ))}
          </dl>
        )}
      </Section>
      {examplesOf(action, panel.model).map(({ title, code }) => (
        <Section key={code} title={t('example_for', { protocol: title })} copy={code}>
          <Code plain>{code}</Code>
        </Section>
      ))}
      {signals.length > 0 && (
        <Section title={t('runs_after')}>
          <ul className={styles['rows']}>
            {signals.map(({ id }) => (
              <li key={id}>
                <Target kind="signal" id={id} {...panel} />
              </li>
            ))}
          </ul>
        </Section>
      )}
      {action.inputs.length > 0 && (
        <Section title={t('inputs')}>
          <ul className={styles['members']}>
            {action.inputs.map((input) => (
              <Member
                key={input.name}
                name={input.name}
                type={input.type}
                labels={input.labels}
                facts={[...inputFacts(input, words), input.from === 'attribute' && t('written_as_it_is')]}
                description={input.description}
              />
            ))}
          </ul>
        </Section>
      )}
      <Section title={t('output')}>
        <p>{action.output.kind === 'nothing' ? t('nothing') : say(action.output.type)}</p>
        {action.output.kind === 'page' && <p className={styles['quiet']}>{t('page_by_page')}</p>}
        <p>
          <RouteLink className={styles['target']} route={{ view: 'action', id: action.id, tab: 'fields' }}>
            {t('all_names')}
          </RouteLink>
        </p>
      </Section>
      <SourceSection source={action.source} />
    </>
  )
}
