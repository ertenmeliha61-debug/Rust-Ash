import type { Action } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import { Icon } from './Icon.tsx'
import { useView } from './view.ts'
import cards from './cards.module.css'
import styles from './CallCard.module.css'

/** Where everything ends: the fields that come back. A click leads to all that is known about them. */
export function ReturnCard({ action: { id, output } }: { action: Action }) {
  const { t, say, called } = useWords()
  const { onNavigate } = useView()
  const always = output.fields.filter((field) => field.always)
  const asked = output.fields.filter((field) => !field.always)
  return (
    <section className={cards['card']} aria-label={t('fields_returned')}>
      <button
        type="button"
        className={`${cards['row']} ${styles['title']}`}
        title={t('all_names')}
        onClick={() => onNavigate({ view: 'action', id, tab: 'fields' })}
      >
        {t('fields_returned')}
        {output.status && <span className={styles['status']}>HTTP {output.status}</span>}
        <Icon name="open" />
      </button>
      <div className={styles['section']}>
        <p>{output.kind === 'nothing' ? t('nothing') : say(output.type)}</p>
        {always.map(({ name, type, labels, nullable }) => (
          <div key={name} className={styles['input']}>
            <code>{name}</code>
            {called(name, labels) && <span>{called(name, labels)}</span>}
            <span className={styles['type']}>{say(type)}</span>
            {nullable && <span className={styles['need']}>{t('can_be_null')}</span>}
          </div>
        ))}
        {asked.length > 0 && (
          <div className={styles['asked']}>
            <span className={styles['type']}>{t('on_request')}</span>
            {asked.map(({ name }) => (
              <code key={name}>{name}</code>
            ))}
          </div>
        )}
      </div>
    </section>
  )
}
