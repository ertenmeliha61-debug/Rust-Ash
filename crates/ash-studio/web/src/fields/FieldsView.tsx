import { useMemo, type ReactNode } from 'react'
import type { Action, Parameter } from '../blueprint.ts'
import { LANGUAGE_NAMES, useWords } from '../i18n/index.tsx'
import { typesUrl } from '../lib/live.ts'
import type { Model } from '../lib/model.ts'
import { RouteLink, usePage } from '../lib/page.tsx'
import { Icon } from '../panels/Icon.tsx'
import { Beside, Code, CopyButton } from '../panels/parts.tsx'
import { commentOf, LANGUAGE_IDS, lineOfAction, linesOfInput, linesOfKey, linesOfReturned, requestOf, unnamed, type Line } from './lines.ts'
import styles from './FieldsView.module.css'

/** What goes into an action and what comes back, each field with its names in all languages, and as code to copy. */
export function FieldsView({ action, model }: { action: Action; model: Model }) {
  const words = useWords()
  const { base, besideAction } = usePage()
  const { t, rich, show } = words
  const { output, parameters, typescript } = action
  const { entry, single, isInQuery, hasKey } = requestOf(action)
  const { sent, always, asked } = useMemo(() => {
    const key = hasKey ? linesOfKey(model.resources.get(action.resource), words) : []
    const record = model.resources.get(action.output.resource ?? '')
    const [always, asked] = [true, false].map((always) =>
      action.output.fields.filter((field) => field.always === always).flatMap((field) => linesOfReturned(field, words, record)),
    )
    return { sent: [...key, ...action.inputs.flatMap((input) => linesOfInput(input, words, isInQuery))], always: always!, asked: asked! }
  }, [action, model, words, isInQuery, hasKey])
  const own = lineOfAction(action, words)
  const missing = unnamed([own, ...sent, ...always, ...asked])
  const names = [...always.slice(0, 1), ...asked.filter(({ depth }) => depth === 0).slice(0, 2)].map(({ name }) => name)

  return (
    <div className={styles['view']} tabIndex={-1}>
      <div className={styles['page']}>
        <RouteLink className={styles['back']} route={{ view: 'action', id: action.id }}>
          <Icon name="back" />
          {t('to_logic')}
        </RouteLink>
        <Beside>{besideAction?.(action)}</Beside>
        <Section title={t('name_of_action')}>
          <Table label={t('name_of_action')} first={t('action')} groups={[{ lines: [own] }]} />
        </Section>

        <Section title={t('fields_to_send')} mark={entry && `${entry.method} ${entry.target}`}>
          {!entry && action.entries.every(({ protocol }) => protocol === 'rust') && <p>{t('only_backend')}</p>}
          {entry && action.inputs.length > 0 && <p>{t(entry.protocol === 'files' ? 'in_form' : isInQuery ? 'in_query' : 'in_body')}</p>}
          {sent.length > 0 ? <Table label={t('fields_to_send')} groups={[{ lines: sent }]} /> : <p>{t('no_inputs')}</p>}
          {parameters.length > 0 && <Parameters names={parameters} />}
        </Section>

        <Section title={t('fields_returned')} mark={output.status && `HTTP ${output.status}`}>
          {output.kind === 'nothing' ? <p>{t('nothing')}</p> : <p>{show(output.type)}</p>}
          {output.status === 204 && output.fields.length > 0 && <p>{t('no_body')}</p>}
          {output.kind === 'page' && output.status && <p>{rich('page_shape', PAGE)}</p>}
          {single && <p>{rich('single_record', { path: `${single.method} ${single.target}` })}</p>}
          {output.fields.length > 0 && (
            <Table
              label={t('fields_returned')}
              groups={[
                { title: asked.length > 0 && t('always_there'), lines: always },
                {
                  title: t('on_request'),
                  about: parameters.includes('fields') && rich('ask_for', { query: `fields=${names.join(',')}` }),
                  lines: asked,
                },
              ]}
            />
          )}
        </Section>

        {typescript && (
          <Section title={t('types_for_code')} copy={typescript}>
            <p>{rich('types_about', { file: { it: <a key="types" href={typesUrl(base)}>types.ts</a> } })}</p>
            <Code>{typescript}</Code>
          </Section>
        )}

        {missing.length > 0 && (
          <Section title={t('names_missing')} copy={LABELS}>
            <p>{rich('names_missing_about', { names: { list: missing } })}</p>
            <Code>{LABELS}</Code>
          </Section>
        )}
      </div>
    </div>
  )
}
const PAGE = { data: 'data', more: 'more', after: 'after', before: 'before', count: 'count', asked: 'count=true' }
/** What a developer still has to write behind a field. */
const LABELS = 'labels: [ko: "", ja: "", en: "", zh_TW: "", zh_CN: ""]'

/** `mark` is code next to the title. */
function Section({ title, mark, copy, children }: { title: string; mark?: string | 0 | null; copy?: string; children: ReactNode }) {
  const { t } = useWords()
  return (
    <section className={styles['section']} aria-label={title}>
      <header>
        <h2>{title}</h2>
        {mark && <code>{mark}</code>}
        {copy && <CopyButton text={copy} label={t('copy', { what: title })} />}
      </header>
      {children}
    </section>
  )
}

interface Group {
  title?: string | false
  about?: ReactNode
  lines: Line[]
}
/** The language of the page stands out, so that nobody has to look for it. */
function Table({ label, first, groups }: { label: string; first?: string; groups: Group[] }) {
  const { t, language } = useWords()
  const mark = (id: string) => ({ lang: id, 'data-current': id === language || undefined })
  return (
    <table className={styles['table']} aria-label={label}>
      <thead>
        <tr>
          <th scope="col">{first ?? t('field')}</th>
          {LANGUAGE_IDS.map((id) => (
            <th key={id} scope="col" {...mark(id)}>
              {LANGUAGE_NAMES[id]}
            </th>
          ))}
        </tr>
      </thead>
      {groups
        .filter(({ lines }) => lines.length > 0)
        .map(({ title, about, lines }) => (
          <tbody key={title || ''}>
            {title && (
              <tr className={styles['group']}>
                <th scope="rowgroup" colSpan={1 + LANGUAGE_IDS.length}>
                  {title}
                  {about && <span>{about}</span>}
                </th>
              </tr>
            )}
            {lines.map((line) => (
              <tr key={line.path}>
                <th scope="row" data-inside={line.depth || undefined} style={{ '--depth': line.depth } as object}>
                  <FieldCell {...line} />
                </th>
                {LANGUAGE_IDS.map((id) => (
                  <td key={id} data-language={LANGUAGE_NAMES[id]} {...mark(id)}>
                    {line.labels[id] ?? <span title={t('no_name')}>–</span>}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        ))}
    </table>
  )
}

function FieldCell(line: Line) {
  const { t, say } = useWords()
  const comment = commentOf(line)
  return (
    <div className={styles['field']}>
      <div>
        <code>{line.name}</code> <span className={styles['type']}>{say(line.type)}</span>
        {line.facts.length > 0 && <p>{line.facts.join(' · ')}</p>}
        {line.description && <p>{line.description}</p>}
      </div>
      <CopyButton text={comment} label={t('copy', { what: comment })} />
    </div>
  )
}

const EXAMPLES: Partial<Record<Parameter, string>> = {
  fields: 'id,author.name',
  after: 'after',
  before: 'before',
  count: 'true',
  sort: '-inserted_at',
  filter: '{"name": {"contains": "a"}}',
}
function Parameters({ names }: { names: Parameter[] }) {
  const { t, rich } = useWords()
  return (
    <>
      <h3>{t('also_in_query')}</h3>
      <dl className={styles['parameters']}>
        {names.map((name) => (
          <div key={name}>
            <dt>
              <code>{name}</code>
            </dt>
            <dd>{rich(`parameter.${name}`, { example: EXAMPLES[name] ?? '' })}</dd>
          </div>
        ))}
      </dl>
    </>
  )
}
