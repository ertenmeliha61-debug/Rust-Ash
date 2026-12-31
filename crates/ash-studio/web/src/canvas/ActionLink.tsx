import { useWords } from '../i18n/index.tsx'
import { isInternal, nameOf } from '../lib/model.ts'
import { Name } from '../lib/Name.tsx'
import { TypeMark } from '../panels/TypeMark.tsx'
import { Icon } from './Icon.tsx'
import { useSelectable, useView } from './view.ts'
import styles from './ActionLink.module.css'

/** Another action, and above it what it has to do with this one. A click selects it, a double click or the small button opens its logic. */
export function ActionLink({ id, note }: { id: string; note?: string }) {
  const { t } = useWords()
  const { model, onNavigate } = useView()
  const selectable = useSelectable({ kind: 'action', id })
  const action = model.actions.get(id)
  if (!action) return <span className={styles['unknown']}>{id}</span>
  const name = nameOf(action, model)
  const open = () => onNavigate({ view: 'action', id })
  return (
    <span className={styles['link']}>
      <button {...selectable} className={styles['main']} title={name} onDoubleClick={open}>
        <TypeMark type={action.type} />
        <span className={styles['text']}>
          {note && <span className={styles['note']}>{note}</span>}
          <span className={styles['name']}>
            <Name>{name}</Name>
          </span>
        </span>
      </button>
      <button type="button" className={styles['open']} aria-label={t('open_named', { name })} title={t('open_logic')} onClick={open}>
        <Icon name="open" />
      </button>
    </span>
  )
}

/** Actions that only other code of the backend calls are hollow. */
export function ActionMark({ id }: { id: string }) {
  const action = useView().model.actions.get(id)!
  return (
    <span className={styles['mark']} data-type={isInternal(action) ? undefined : action.type}>
      <TypeMark type={action.type} />
    </span>
  )
}
