import { useWords } from '../i18n/index.tsx'
import type { Beside, Exit } from './layout/logic.ts'
import { ActionLink } from './ActionLink.tsx'
import { Icon } from './Icon.tsx'
import { useSelectable, useView } from './view.ts'
import cards from './cards.module.css'
import styles from './SideCards.module.css'

const MESSAGES = 4

/** One way in which a call can end. It selects the first step that ends it like that. */
export function ExitCard({ action, exit: { status, code, messages, steps } }: { action: string; exit: Exit }) {
  const { t, ended } = useWords()
  const { selection } = useView()
  const selectable = useSelectable({ kind: 'step', action, step: steps[0]! })
  const pressed = selection?.kind === 'step' && steps.includes(selection.step)
  return (
    <button {...selectable} aria-pressed={pressed} className={styles['exit']}>
      <span className={styles['pill']}>
        <strong>{status}</strong> {ended({ code })}
      </span>
      {messages.slice(0, MESSAGES).map((message) => (
        <span key={message} className={styles['message']}>
          {message}
        </span>
      ))}
      {messages.length > MESSAGES && <span className={styles['more']}>{t('more', { count: messages.length - MESSAGES })}</span>}
    </button>
  )
}

/** A resource, an action or a signal that takes part in a stage. */
export function BesideCard({ beside: { kind, targets, labels } }: { beside: Beside }) {
  const { linked } = useWords()
  const { model } = useView()
  const note = labels.map(linked).join(', ')
  const target = targets[0]!
  if (targets.length > 1) {
    return (
      <div className={`${cards['side']} ${styles['several']}`}>
        <span className={styles['note']}>{note}</span>
        {targets.map((id) => (
          <ActionLink key={id} id={id} />
        ))}
      </div>
    )
  }
  if (kind === 'action') {
    return (
      <div className={cards['side']}>
        <ActionLink id={target} note={note} />
      </div>
    )
  }
  const name = (kind === 'signal' ? model.signals : model.resources).get(target)?.name ?? target
  return <OtherCard kind={kind} id={target} name={name} note={note} />
}

function OtherCard({ kind, id, name, note }: { kind: 'resource' | 'signal'; id: string; name: string; note: string }) {
  const selectable = useSelectable({ kind, id })
  return (
    <button {...selectable} className={cards['side']}>
      <Icon name={kind} />
      <span className={styles['text']}>
        <span className={styles['note']}>{note}</span>
        <span className={styles['name']} title={name}>
          {name}
        </span>
      </span>
    </button>
  )
}

/** An action that runs because of a signal. */
export function HeardCard({ action, listener }: { action: string; listener: string }) {
  const { t } = useWords()
  const { model } = useView()
  // Most have no name of their own.
  const isNamed = model.actions.get(action)?.name !== listener
  return (
    <div className={cards['side']}>
      <ActionLink id={action} note={isNamed ? t('listener', { name: listener }) : t('listens')} />
    </div>
  )
}
