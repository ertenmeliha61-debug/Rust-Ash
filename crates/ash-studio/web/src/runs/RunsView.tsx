import { Icon } from '../canvas/Icon.tsx'
import { useWords } from '../i18n/index.tsx'
import { askingFor, nameOf, type Model } from '../lib/model.ts'
import { Name } from '../lib/Name.tsx'
import { RouteLink, usePage } from '../lib/page.tsx'
import { absolute, relative, rowsOf, useRuns, type Row } from '../lib/runs.ts'
import { TypeMark } from '../panels/TypeMark.tsx'
import styles from './RunsView.module.css'

/** What starts by itself or later: when it does, and how that went the last time. */
export function RunsView({ model }: { model: Model }) {
  const { t } = useWords()
  const { report, at } = useRuns(usePage().base)
  if (!report) return null
  const rows = rowsOf(model, report.runs)
  return (
    <div className={styles['view']}>
      <section className={styles['page']} aria-label={t('runs')}>
        {report.queue !== 'works' && <p className={styles['notice']}>{t(report.queue === 'none' ? 'no_queue' : 'runs_unreadable')}</p>}
        {rows.length === 0 ? (
          report.queue === 'works' && <p className={styles['notice']}>{t('no_runs')}</p>
        ) : (
          <table className={styles['table']} aria-label={t('runs')}>
            <thead>
              <tr>
                {(['run_what', 'run_when', 'run_next', 'run_last', 'run_jobs'] as const).map((column) => (
                  <th key={column} scope="col">
                    {t(column)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <RunRow key={`${row.action.id} ${row.trigger?.name ?? row.run?.trigger}`} {...row} model={model} now={at} />
              ))}
            </tbody>
          </table>
        )}
      </section>
    </div>
  )
}

function RunRow({ action, trigger, run, model, now }: Row & { model: Model; now: Date }) {
  const { t, show, say, called, language } = useWords()
  const label = called(action.name, action.labels)
  const asking = askingFor(action, model).map((other) => nameOf(other, model))
  const asked = asking.length ? t('when_done', { actions: asking.join(', ') }) : t('when_asked')
  const failed = run !== null && (run.worked === false || run.failed > 0)
  const count = run ? run.waiting + run.running + run.failed : 0
  const time = (time: string) => (
    <time dateTime={time}>
      {absolute(language, time)}
      <span className={styles['quiet']}>{relative(language, time, now)}</span>
    </time>
  )
  return (
    <tr data-failed={failed || undefined}>
      <th scope="row">
        {/* The whole row leads there. */}
        <RouteLink className={styles['action']} route={{ view: 'action', id: action.id }}>
          <TypeMark type={action.type} />
          <span>
            <Name>{nameOf(action, model)}</Name>
            {label && <span className={styles['quiet']}>{label}</span>}
          </span>
        </RouteLink>
      </th>
      <td data-column={t('run_when')}>
        <div>
          {trigger ? show(trigger.title) : run?.trigger ? <code>{run.trigger}</code> : asked}
          {trigger?.code && (
            <code className={styles['quiet']}>
              {trigger.code}
              {trigger.timezone && !say(trigger.title).includes(trigger.timezone) && ` ${trigger.timezone}`}
            </code>
          )}
          {trigger?.condition && <code className={styles['quiet']}>{trigger.condition}</code>}
        </div>
      </td>
      <td data-column={t('run_next')} data-empty={!run?.next || undefined}>
        <div>{run?.next ? time(run.next) : <span className={styles['none']}>–</span>}</div>
      </td>
      <td data-column={t('run_last')}>
        <div>
          {run?.last ? time(run.last) : <span className={styles['none']}>{t('run_never')}</span>}
          {run?.worked !== undefined && run.worked !== null && (
            <span className={styles['result']} data-worked={run.worked}>
              <Icon name={run.worked ? 'validation' : 'fail'} />
              {t(run.worked ? 'run_worked' : 'run_failed')}
            </span>
          )}
          {run?.error && <span className={styles['error']} title={run.error}>{run.error}</span>}
        </div>
      </td>
      <td data-column={t('run_jobs')} data-empty={!count || undefined}>
        <ul className={styles['counts']}>
          {(['waiting', 'running', 'failed'] as const).map((kind) =>
            run?.[kind] ? (
              <li key={kind} data-kind={kind}>
                {t(`count_${kind}`, { count: run[kind] })}
              </li>
            ) : null,
          )}
          {!count && <li className={styles['none']}>–</li>}
        </ul>
      </td>
    </tr>
  )
}
