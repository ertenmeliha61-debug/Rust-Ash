import type { Action, Failure, Policy, Stage, Step } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import { Outline } from '../logic/Outline.tsx'
import styles from './Inspector.module.css'
import { Code, LinksSection, Section, SourceSection, Title, type PanelProps } from './parts.tsx'

export function StepPanel({ action, stage, step, ...panel }: { action: Action; stage: Stage; step: Step } & PanelProps) {
  const { t, rich, show, say } = useWords()
  const reactors = step.links.flatMap((link) => (link.kind === 'reactor' ? (panel.model.reactors.get(link.id) ?? []) : []))
  return (
    <>
      <Title kind={t(`kind.${step.kind}`)}>{show(step.title)}</Title>
      {step.detail && <Code short>{step.detail}</Code>}
      {step.description && <p>{show(step.description)}</p>}
      {step.notes.map((note) => (
        <p key={say(note)}>{show(note)}</p>
      ))}
      <p className={styles['quiet']}>
        {t('step_place', { at: action.stages.indexOf(stage) + 1, count: action.stages.length, stage: stage.title })}
        <br />
        {t(`origin.${step.origin}`)} {stage.in_transaction && t('undone_later')}
      </p>

      {step.conditions.length > 0 && (
        <Section title={t('only_runs_when')}>
          <ul className={styles['rows']}>
            {step.conditions.map((condition) => (
              <li key={say(condition)}>
                <span>{rich('in_case', { claim: condition })}</span>
              </li>
            ))}
          </ul>
        </Section>
      )}
      {step.cases.length > 0 && (
        <Section title={t('cases')}>
          <ol className={styles['checks']}>
            {step.cases.map((one, at) => (
              <li key={at}>
                <span>{show(one.when)}</span>
                <span>{show(one.then)}</span>
              </li>
            ))}
          </ol>
        </Section>
      )}
      {step.logic.length > 0 && (
        <Section title={t('what_it_does')}>
          <Outline nodes={step.logic} {...panel} />
          <p className={styles['quiet']}>{t('read_from_source')}</p>
        </Section>
      )}
      {step.policy && <PolicySection policy={step.policy} />}
      {step.failure && <FailureSection failure={step.failure} />}
      {step.options.length > 0 && (
        <Section title={t('options')}>
          <dl className={styles['pairs']}>
            {step.options.map(({ name, value }) => (
              <div key={say(name)}>
                <dt>{typeof name === 'string' ? <code>{name}</code> : say(name)}</dt>
                <dd>{typeof value === 'string' ? <code>{value}</code> : say(value)}</dd>
              </div>
            ))}
          </dl>
        </Section>
      )}
      {reactors.map((reactor) => (
        <Section key={reactor.id} title={t('steps_of', { name: reactor.name })}>
          <ol className={styles['steps']}>
            {reactor.steps.map((inner) => (
              <li key={inner.id}>
                <button
                  type="button"
                  className={styles['target']}
                  onClick={() => panel.onSelect({ kind: 'reactor-step', reactor: reactor.id, step: inner.id })}
                >
                  {inner.name}
                </button>
                <span className={styles['quiet']}>{show(inner.title)}</span>
              </li>
            ))}
          </ol>
        </Section>
      ))}
      <LinksSection links={step.links.filter((link) => link.kind !== 'reactor')} {...panel} />
      <SourceSection source={step.source} />
    </>
  )
}

function PolicySection({ policy }: { policy: Policy }) {
  const { t, rich } = useWords()
  return (
    <Section title={t('who_may')}>
      <ol className={styles['checks']}>
        {policy.checks.map((check, at) => (
          <li key={at}>
            <span>{t(`effect.${check.effect}`)}</span>
            {typeof check.text === 'string' ? <code>{check.text}</code> : <span>{rich('in_case', { claim: check.text })}</span>}
            {check.filters && <p>{t('leaves_out')}</p>}
          </li>
        ))}
      </ol>
      <p className={styles['quiet']}>
        {policy.checks.length > 1 && t('first_wins')} {t('else_refused')} {policy.bypass && t('is_bypass')}
      </p>
    </Section>
  )
}

function FailureSection({ failure }: { failure: Failure }) {
  const { t, rich, ended } = useWords()
  const [code, message] = [failure.code, failure.message ?? '…'].map((text) => JSON.stringify(text))
  return (
    <Section title={t('when_it_fails')}>
      <p>
        {rich('ends_with', { status: { it: <strong className={styles['failure']}>{`${failure.status} ${ended(failure)}`}</strong> } })}
      </p>
      <Code short>{`{ "errors": [{\n  "code": ${code},\n  "message": ${message}\n}] }`}</Code>
      {!failure.message && <p className={styles['quiet']}>{t('message_varies')}</p>}
    </Section>
  )
}
