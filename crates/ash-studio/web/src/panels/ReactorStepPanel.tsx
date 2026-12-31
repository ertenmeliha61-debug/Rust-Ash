import type { Reactor, ReactorStep } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import { findReactorStep } from '../lib/model.ts'
import { Outline } from '../logic/Outline.tsx'
import styles from './Inspector.module.css'
import { LinksSection, Section, SourceSection, Title, type PanelProps } from './parts.tsx'

export function ReactorStepPanel({ reactor, step, ...panel }: { reactor: Reactor; step: ReactorStep } & PanelProps) {
  const { t, rich, say, show } = useWords()
  const select = (id: string) => panel.onSelect({ kind: 'reactor-step', reactor: reactor.id, step: id })
  const failures = [
    step.max_retries ? t('retries_why', { count: step.max_retries }) : '',
    step.compensate ? t('compensate_why') : '',
    step.undo ? t('undo_why') : '',
  ].filter(Boolean)
  return (
    <>
      <Title kind={<span>{rich('step_of_reactor', { kind: step.kind, name: reactor.name })}</span>}>{show(step.title)}</Title>
      {step.description && <p>{step.description}</p>}
      {step.conditional && <p className={styles['quiet']}>{t('conditional_why')}</p>}
      {reactor.returns === step.id && <p className={styles['quiet']}>{t('returned_why')}</p>}

      {step.logic.length > 0 && (
        <Section title={t('what_it_does')}>
          <Outline nodes={step.logic} {...panel} />
          <p className={styles['quiet']}>{t('read_from_source')}</p>
        </Section>
      )}
      {step.arguments.length > 0 && (
        <Section title={t('arguments')}>
          <dl className={styles['pairs']}>
            {step.arguments.map((argument) => (
              <div key={argument.name}>
                <dt>{argument.name}</dt>
                <dd>
                  <span className={styles['quiet']}>{t(`from_${argument.from}`)}</span> <code>{argument.text}</code>
                </dd>
              </div>
            ))}
          </dl>
        </Section>
      )}
      {step.after.length > 0 && (
        <Section title={t('waits_for')}>
          <ul className={styles['rows']}>
            {step.after.map((id) => (
              <li key={id}>
                <button type="button" className={styles['target']} onClick={() => select(id)}>
                  {findReactorStep(reactor.steps, id)?.name ?? id}
                </button>
              </li>
            ))}
          </ul>
        </Section>
      )}
      {failures.length > 0 && (
        <Section title={t('when_something_fails')}>
          {failures.map((text) => (
            <p key={text}>{text}</p>
          ))}
        </Section>
      )}
      {step.branches.map((branch, at) => (
        <Section key={at} title={branch.label ? say(branch.label) : t('steps_inside')}>
          {branch.steps.length ? (
            <ol className={styles['steps']}>
              {branch.steps.map((inner) => (
                <li key={inner.id}>
                  <button type="button" className={styles['target']} onClick={() => select(inner.id)}>
                    {inner.name}
                  </button>
                  <span className={styles['quiet']}>{show(inner.title)}</span>
                </li>
              ))}
            </ol>
          ) : (
            <p className={styles['quiet']}>{t('nothing_happens')}</p>
          )}
        </Section>
      ))}
      <LinksSection links={step.links} {...panel} />
      <SourceSection source={step.source} />
    </>
  )
}
