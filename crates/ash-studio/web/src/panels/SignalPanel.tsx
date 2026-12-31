import type { Signal } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import styles from './Inspector.module.css'
import { Member, Section, Target, Title, type PanelProps } from './parts.tsx'

export function SignalPanel({ signal, ...panel }: { signal: Signal } & PanelProps) {
  const { t, rich } = useWords()
  return (
    <>
      <Title kind={t('signal_of', { group: signal.group })}>{signal.name}</Title>
      {signal.description && <p>{signal.description}</p>}
      <p className={styles['quiet']}>{t(`phase.${signal.phase}`)}</p>

      {signal.arguments.length > 0 && (
        <Section title={t('arguments')}>
          <ul className={styles['members']}>
            {signal.arguments.map(({ name, type, required }) => (
              <Member key={name} name={name} type={type} facts={[t(required ? 'required' : 'optional')]} />
            ))}
          </ul>
        </Section>
      )}
      {signal.emitted_by.length > 0 && (
        <Section title={t('emitted_by')}>
          <ul className={styles['rows']}>
            {signal.emitted_by.map((id) => (
              <li key={id}>
                <Target kind="action" id={id} {...panel} />
              </li>
            ))}
          </ul>
        </Section>
      )}
      <Section title={t('heard_by')}>
        {signal.heard_by.length ? (
          <ul className={styles['rows']}>
            {signal.heard_by.map(({ listener, action }) => (
              <li key={`${listener} ${action}`}>
                <Target kind="action" id={action} {...panel} />
                <span className={styles['quiet']}>{rich('as_listener', { name: listener })}</span>
              </li>
            ))}
          </ul>
        ) : (
          <p className={styles['quiet']}>{t('nobody_listens')}</p>
        )}
      </Section>
    </>
  )
}
