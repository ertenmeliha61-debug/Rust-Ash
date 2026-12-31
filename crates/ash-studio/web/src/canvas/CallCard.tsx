import type { ReactNode } from 'react'
import type { Action, Entry, Input, Trigger } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import { askingFor, type Model } from '../lib/model.ts'
import { Name } from '../lib/Name.tsx'
import { PROTOCOL } from '../lib/words.ts'
import { ActionLink } from './ActionLink.tsx'
import { Icon } from './Icon.tsx'
import { actionsIn } from './layout/map.ts'
import { useSelectable } from './view.ts'
import cards from './cards.module.css'
import styles from './CallCard.module.css'

/** Where everything starts: how the action is called, and with what. */
export function CallCard({ action, model }: { action: Action; model: Model }) {
  const { t, rich } = useWords()
  const selectable = useSelectable({ kind: 'action', id: action.id })
  const signals = model.blueprint.signals.filter((signal) => signal.heard_by.some((heard) => heard.action === action.id))
  const reactors = model.blueprint.reactors.filter((reactor) => reactor.steps.flatMap(actionsIn).includes(action.id))
  const later = askingFor(action, model).map(({ id }) => id)
  const inside = signals.length + reactors.length + later.length > 0
  return (
    <div className={cards['card']}>
      <button {...selectable} className={`${cards['row']} ${styles['title']}`}>
        {t('how_it_is_called')}
      </button>
      {action.description && <p className={styles['about']}>{action.description}</p>}
      {action.entries.length > 0 && (
        <ul className={styles['entries']}>
          {[...Map.groupBy(action.entries, ({ protocol }) => protocol).values()].flatMap((same) =>
            same.map((entry, at) => <EntryRow key={`${entry.method} ${entry.target}`} entry={entry} first={at === 0} />),
          )}
        </ul>
      )}
      {action.triggers.length > 0 && (
        <section className={styles['section']}>
          {action.triggers.map((trigger) => (
            <TriggerRow key={trigger.name} {...trigger} />
          ))}
        </section>
      )}
      {(inside || (action.entries.length === 0 && action.triggers.length === 0)) && (
        <section className={styles['section']}>
          {action.entries.length === 0 && action.triggers.length === 0 && <p>{t('only_backend')}</p>}
          {signals.map((signal) => (
            <Caller key={signal.id} icon="signal" by={signal.emitted_by}>
              {rich(signal.emitted_by.length ? 'on_signal_of' : 'on_signal', { name: signal.name })}
            </Caller>
          ))}
          {later.length > 0 && (
            <Caller icon="job" by={later}>
              {t('later_by')}
            </Caller>
          )}
          {reactors.map((reactor) => {
            const by = runnersOf(reactor.id, model)
            return (
              <Caller key={reactor.id} icon="reactor" by={by}>
                {rich(by.length ? 'in_reactor_of' : 'in_reactor', { name: reactor.name })}
              </Caller>
            )
          })}
        </section>
      )}
      <section className={styles['section']} data-line>
        <h3>{t(action.inputs.length > 0 ? 'inputs' : 'no_inputs')}</h3>
        {action.inputs.map((input) => (
          <InputRow key={input.name} {...input} />
        ))}
      </section>
    </div>
  )
}

const runnersOf = (reactor: string, { blueprint }: Model) =>
  blueprint.actions
    .filter((action) => action.stages.some((stage) => stage.steps.some((step) => step.links.some(({ kind, id }) => kind === 'reactor' && id === reactor))))
    .map(({ id }) => id)

function EntryRow({ entry: { protocol, method, target, path }, first }: { entry: Entry; first: boolean }) {
  const { t } = useWords()
  return (
    <li className={styles['entry']} title={path ? t('served_at', { path }) : undefined}>
      <span className={styles['protocol']}>{first && (protocol === 'admin' ? t('admin_pages') : PROTOCOL[protocol])}</span>
      <code>
        {protocol !== 'admin' && <span className={styles['method']}>{method} </span>}
        <Name>{target}</Name>
      </code>
    </li>
  )
}

function TriggerRow({ kind, title, code, timezone, condition, notes }: Trigger) {
  const { rich, show, say } = useWords()
  return (
    <div className={styles['caller']}>
      <Icon name={kind} />
      <div>
        <p className={styles['start']}>
          <span>
            {show(title)}
            {timezone && !say(title).includes(timezone) && ` (${timezone})`}
          </span>
          {code && <code>{code}</code>}
        </p>
        {condition && <p className={styles['more']}>{rich('on_condition', { condition })}</p>}
        {notes.map((note) => (
          <p key={say(note)} className={styles['more']}>
            {show(note)}
          </p>
        ))}
      </div>
    </div>
  )
}

function Caller({ icon, by, children }: { icon: 'signal' | 'reactor' | 'job'; by: string[]; children: ReactNode }) {
  return (
    <div className={styles['caller']}>
      <Icon name={icon} />
      <div>
        <p>{children}</p>
        {by.map((id) => (
          <ActionLink key={id} id={id} />
        ))}
      </div>
    </div>
  )
}

function InputRow({ name, type, labels, required, default: preset, constraints }: Input) {
  const { t, rich, say, called } = useWords()
  return (
    <div className={styles['input']}>
      <code>{name}</code>
      {called(name, labels) && <span>{called(name, labels)}</span>}
      <span className={styles['type']}>{say(type)}</span>
      <span className={styles['need']}>{required ? t('required') : preset === null ? t('optional') : rich('by_default', { value: preset })}</span>
      {constraints.length > 0 && (
        <ul className={styles['constraints']}>
          {constraints.map((constraint) => (
            <li key={say(constraint)}>{say(constraint)}</li>
          ))}
        </ul>
      )}
    </div>
  )
}
