import { Fragment } from 'react'
import type { LogicNode, Policy, Stage, Step } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import { shownLogic, unseenIn, type Selection } from '../lib/model.ts'
import { Outline } from '../logic/Outline.tsx'
import { Icon } from './Icon.tsx'
import { UnseenMark } from './UnseenMark.tsx'
import { useSelectable, useView } from './view.ts'
import cards from './cards.module.css'
import styles from './StageCard.module.css'

export function StageCard({ action, stage }: { action: string; stage: Stage }) {
  const { t, say } = useWords()
  return (
    <section className={cards['card']} aria-label={say(stage.title)}>
      <header className={styles['header']}>
        <h2>{say(stage.title)}</h2>
        {stage.summary && <p>{say(stage.summary)}</p>}
      </header>
      {stage.steps.map((step) => (
        <Fragment key={step.id}>
          <StepRow action={action} step={step} isLast={step === stage.steps.at(-1)} />
          {step.logic.length > 0 && <Logic className={styles['logic']} of={step} selection={{ kind: 'step', action, step: step.id }} />}
        </Fragment>
      ))}
      {stage.steps.length === 0 && <p className={styles['empty']}>{t('nothing_to_do')}</p>}
    </section>
  )
}

/** What the functions of a step do. The inspector has the rest when there is too much of it. The card says when something in that rest could not be followed. */
export function Logic({ of, selection, className }: { of: { logic: LogicNode[] }; selection: Selection; className: string | undefined }) {
  const { t } = useWords()
  const { model, onSelect, onNavigate } = useView()
  const { nodes, hidden, unseen } = shownLogic(of)
  return (
    <div className={className}>
      <Outline nodes={nodes} {...{ model, onSelect, onNavigate }} />
      {hidden > 0 && (
        <button type="button" className={styles['more']} data-unseen={unseen > 0 || undefined} onClick={() => onSelect(selection)}>
          {unseen > 0 && <Icon name="unseen" />}
          {unseen > 0 ? t('more_unseen', { count: hidden, unseen }) : t('more', { count: hidden })}
        </button>
      )}
    </div>
  )
}

/** Where a step comes from, when it is not written in the action. */
const SHARED = { action: null, framework: null, pipeline: 'of_pipeline', resource: 'of_resource', domain: 'of_domain', extension: null } as const

function StepRow({ action, step, isLast }: { action: string; step: Step; isLast: boolean }) {
  const { t, rich, show, say } = useWords()
  const selectable = useSelectable({ kind: 'step', action, step: step.id })
  const shared = SHARED[step.origin]
  return (
    <button {...selectable} className={cards['row']} data-row={step.id}>
      <Icon name={step.kind} />
      <span className={styles['text']}>
        <span className={styles['first']}>
          <span className={styles['title']}>{show(step.title)}</span>
          <UnseenMark count={unseenIn(step.logic)} />
          {shared && <span className={styles['origin']}>{t(shared)}</span>}
        </span>
        {step.detail && <code className={styles['detail']}>{step.detail}</code>}
        {step.conditions.map((condition) => (
          <span key={say(condition)} className={styles['condition']}>
            {rich('only_when', { condition })}
          </span>
        ))}
        {step.cases.length > 0 && (
          <span className={styles['cases']}>
            {step.cases.map((one, at) => (
              <span key={at}>
                <span className={styles['effect']}>{show(one.when)}</span>
                <span>{show(one.then)}</span>
              </span>
            ))}
          </span>
        )}
        {step.notes.map((note) => (
          <span key={say(note)} className={`${styles['condition']} ${styles['more_about']}`}>
            {show(note)}
          </span>
        ))}
        {step.policy && <Checks {...step.policy} isLast={isLast} />}
      </span>
    </button>
  )
}

function Checks({ bypass, checks, isLast }: Policy & { isLast: boolean }) {
  const { t, rich } = useWords()
  return (
    <span className={styles['checks']}>
      {checks.map(({ effect, text, filters }, at) => (
        <span key={at} className={styles['check']}>
          <span className={styles['effect']}>{t(`effect.${effect}`)}</span>
          <span>
            {typeof text === 'string' ? <code>{text}</code> : rich('in_case', { claim: text })}
            {filters && <span className={styles['note']}>{t('hides_records')}</span>}
          </span>
        </span>
      ))}
      {bypass && !isLast && <span className={styles['note']}>{t('skips_policies')}</span>}
    </span>
  )
}

export function TransactionLabel() {
  const { t } = useWords()
  return (
    <div className={styles['transaction']}>
      <span>{t('transaction')}</span>
      <span>{t('undone_together')}</span>
    </div>
  )
}
