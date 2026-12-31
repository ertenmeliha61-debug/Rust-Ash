import type { Link, Reactor, ReactorStep } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import type { Model } from '../lib/model.ts'
import { ActionLink } from './ActionLink.tsx'
import { Icon } from './Icon.tsx'
import { Logic } from './StageCard.tsx'
import { useSelectable, useView } from './view.ts'
import styles from './ReactorCards.module.css'

/** The steps, and all steps inside of them. */
export const stepsIn = (steps: ReactorStep[]): ReactorStep[] =>
  steps.flatMap((step) => [step, ...stepsIn(step.branches.flatMap((branch) => branch.steps))])

export function ReactorHead({ reactor: { name, description, returns } }: { reactor: Reactor }) {
  const { t } = useWords()
  return (
    <header className={styles['head']}>
      <Icon name="reactor" />
      <div>
        <h3>{name}</h3>
        {description && <p>{description}</p>}
        {returns === null && <p>{t('returns_all')}</p>}
      </div>
    </header>
  )
}

export function InputPill({ name, default: preset }: { name: string; default: string | null }) {
  const { t } = useWords()
  return (
    <code className={styles['input']} title={t('reactor_input')}>
      {name}
      {preset !== null && <span> = {preset}</span>}
    </code>
  )
}

export function ReactorStepCard({ reactor, step }: { reactor: Reactor; step: ReactorStep }) {
  const selectable = useSelectable({ kind: 'reactor-step', reactor: reactor.id, step: step.id })
  const { show } = useWords()
  const { model } = useView()
  const actions = step.links.filter(({ kind }) => kind === 'action')
  const others = step.links.filter(({ kind }) => kind !== 'action').map((link) => partOf(link, model)?.name ?? link.id)
  return (
    <div className={styles['step']} data-frame={step.branches.length > 0 || undefined} data-selected={selectable['aria-pressed'] || undefined}>
      <button {...selectable} className={styles['main']}>
        <span className={styles['title']}>{show(step.title)}</span>
        <code className={styles['name']}>{step.name}</code>
        <Marks step={step} returned={reactor.returns === step.id} />
      </button>
      {step.logic.length > 0 && <Logic className={styles['logic']} of={step} selection={{ kind: 'reactor-step', reactor: reactor.id, step: step.id }} />}
      {actions.map(({ id }) => (
        <div key={id} className={styles['link']}>
          <ActionLink id={id} />
        </div>
      ))}
      {others.length > 0 && <p className={styles['others']}>{[...new Set(others)].join(', ')}</p>}
    </div>
  )
}

const partOf = ({ kind, id }: Link, { reactors, signals, resources }: Model) =>
  (kind === 'reactor' ? reactors : kind === 'signal' ? signals : resources).get(id)

function Marks({ step, returned }: { step: ReactorStep; returned: boolean }) {
  const { t } = useWords()
  const retries = step.max_retries ?? 0
  if (!step.conditional && !step.undo && !step.compensate && retries === 0 && !returned) return null
  return (
    <span className={styles['marks']}>
      {step.conditional && <Mark icon="conditional" text={t('conditional')} title={t('conditional_why')} />}
      {retries > 0 && <Mark icon="retry" text={`×${retries}`} title={t('retries_why', { count: retries })} />}
      {step.undo && <Mark icon="undo" text={t('undo')} title={t('undo_why')} />}
      {step.compensate && <Mark icon="compensate" text={t('compensate')} title={t('compensate_why')} />}
      {returned && <Mark icon="return" text={t('returned')} title={t('returned_why')} />}
    </span>
  )
}

const Mark = ({ icon, text, title }: { icon: Parameters<typeof Icon>[0]['name']; text: string; title: string }) => (
  <span className={styles['mark']} title={title}>
    <Icon name={icon} />
    {text}
  </span>
)

export function BranchLabel({ label, steps }: ReactorStep['branches'][number]) {
  const { t, say } = useWords()
  const text = label ? say(label) : ''
  return <p className={styles['branch']}>{steps.length ? text : t('branch_empty', { label: text })}</p>
}
