import type { StateMachine, Transition } from '../blueprint.ts'
import { Icon } from '../canvas/Icon.tsx'
import { useWords } from '../i18n/index.tsx'
import type { Model } from '../lib/model.ts'
import styles from './States.module.css'
import { TypeMark } from './TypeMark.tsx'

interface Props {
  machine: StateMachine
  model: Model
  /** Without it, the actions are only names. */
  onOpen?: (action: string) => void
}

/** Each state with the actions that lead out of it, and where to. */
export function States({ machine: { states, transitions }, model, onOpen }: Props) {
  const { t, called } = useWords()
  const nameOf = (name: string) => {
    const state = states.find((state) => state.name === name)
    return (state && called(name, state.labels)) ?? name
  }
  const stepsOf = (of: Transition[]) =>
    of.map(({ action: id, to }) => {
      const action = model.actions.get(id)
      const inside = (
        <>
          {action && <TypeMark type={action.type} />}
          {action ? (called(action.name, action.labels) ?? action.name) : id}
        </>
      )
      return (
        <span key={`${id} ${to}`} className={styles['step']}>
          {onOpen ? (
            <button type="button" onClick={() => onOpen(id)}>
              {inside}
            </button>
          ) : (
            <span className={styles['action']}>{inside}</span>
          )}
          <span className={styles['to']}>
            <Icon name="to" />
            {to.map(nameOf).join(' · ')}
          </span>
        </span>
      )
    })
  // Without a state before it, an action makes a new record, or it does not matter which state that is.
  const changes = ({ action }: Transition) => ['update', 'destroy'].includes(model.actions.get(action)?.type ?? '')
  const open = transitions.filter(({ from }) => from.length === 0)
  const [always, creating] = [open.filter(changes), open.filter((one) => !changes(one))]
  return (
    <span className={styles['states']}>
      {[
        { title: t('state_new'), steps: creating },
        { title: t('state_any'), steps: always },
      ].map(
        ({ title, steps }) =>
          steps.length > 0 && (
            <span key={title} className={styles['state']}>
              <span className={styles['name']}>{title}</span>
              {stepsOf(steps)}
            </span>
          ),
      )}
      {states.map(({ name, labels, initial }) => {
        const steps = transitions.filter(({ from }) => from.includes(name))
        const label = called(name, labels)
        return (
          <span key={name} className={styles['state']} data-initial={initial || undefined} data-last={steps.length === 0 || undefined}>
            <span className={styles['name']}>
              <code>{name}</code>
              {label && <span>{label}</span>}
              {(initial || steps.length === 0) && <span className={styles['mark']}>{t(initial ? 'state_first' : 'state_last')}</span>}
            </span>
            {stepsOf(steps)}
          </span>
        )
      })}
    </span>
  )
}
