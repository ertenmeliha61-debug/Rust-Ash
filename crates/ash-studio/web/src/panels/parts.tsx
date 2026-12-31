import { useEffect, useMemo, useState, type ReactNode } from 'react'
import type { Labels, Link, Source, Text } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import { dedent, tokensOf } from '../lib/highlight.ts'
import type { Model, Route, Selection } from '../lib/model.ts'
import { Name } from '../lib/Name.tsx'
import { Icon } from './Icon.tsx'
import styles from './Inspector.module.css'
import { TypeMark } from './TypeMark.tsx'

/** What the panels of the inspector are made of. */

export interface PanelProps {
  model: Model
  onSelect: (selection: Selection) => void
  onNavigate: (route: Route) => void
}

export function Title({ kind, labels, children }: { kind: ReactNode; labels?: Labels; children: ReactNode }) {
  const { called } = useWords()
  const label = labels && typeof children === 'string' && called(children, labels)
  return (
    <header className={styles['title']}>
      <p>{kind}</p>
      <h2>
        {children}
        {label && <span>{label}</span>}
      </h2>
    </header>
  )
}

/** What the page around this one has to say about it. */
export const Beside = ({ children }: { children: ReactNode }) => (children ? <div className={styles['beside']} data-outside>{children}</div> : null)

/** With `copy`, there is a button for that next to the title. */
export function Section({ title, copy, children }: { title: string; copy?: string; children: ReactNode }) {
  const { t } = useWords()
  return (
    <section className={styles['section']}>
      <h3>
        {title}
        {copy && <CopyButton text={copy} label={t('copy', { what: title })} />}
      </h3>
      {children}
    </section>
  )
}

/** Rust and JSON have a few colours. Other languages are shown as they are. What is short should be there as a whole, and
 * goes on in the next line. */
export function Code({ plain = false, short = false, children }: { plain?: boolean; short?: boolean; children: string }) {
  const tokens = useMemo(
    () => (plain ? [{ kind: 'text' as const, text: children }] : tokensOf(dedent(children))),
    [plain, children],
  )
  return (
    <pre className={styles['code']} data-short={short || undefined} tabIndex={0}>
      <code>
        {tokens.map(({ kind, text }, at) => (kind === 'text' ? text : <span key={at} data-token={kind}>{text}</span>))}
      </code>
    </pre>
  )
}

export function CopyButton({ text, label }: { text: string; label: string }) {
  const { t } = useWords()
  const [copied, setCopied] = useState(false)
  useEffect(() => {
    if (!copied) return
    const timer = setTimeout(() => setCopied(false), 1500)
    return () => clearTimeout(timer)
  }, [copied])
  // Browsers only have a clipboard for `https` and `localhost`.
  const copy = () => void navigator.clipboard?.writeText(text).then(() => setCopied(true))
  return (
    <button
      type="button"
      className={styles['copy']}
      title={label}
      aria-label={copied ? t('copied') : label}
      onClick={copy}
    >
      <Icon name={copied ? 'done' : 'copy'} />
    </button>
  )
}

export function SourceSection({ source }: { source: Source | null }) {
  const { t } = useWords()
  if (!source) return null
  const place = `${source.file}:${source.line}`
  return (
    <Section title={t('source')} copy={place}>
      <code className={styles['place']}>
        <Name>{place}</Name>
      </code>
      {source.code && <Code>{source.code}</Code>}
    </Section>
  )
}

/** The action opens, and everything else is selected. What the document does not have is only text. */
export function Target({ kind, id, model, onSelect, onNavigate }: { kind: Link['kind']; id: string } & PanelProps) {
  const short = id.split('::').at(-1)
  if (kind === 'action') {
    const action = model.actions.get(id)
    if (!action) return <span>{short}</span>
    return (
      <button type="button" className={styles['target']} onClick={() => onNavigate({ view: 'action', id })}>
        <TypeMark type={action.type} />
        {model.resources.get(action.resource)?.name}.{action.name}
      </button>
    )
  }
  const found = kind === 'resource' ? model.resources.get(id) : kind === 'signal' ? model.signals.get(id) : undefined
  if (!found || kind === 'reactor') return <span>{model.reactors.get(id)?.name ?? short}</span>
  return (
    <button type="button" className={styles['target']} onClick={() => onSelect({ kind, id })}>
      {found.name}
    </button>
  )
}

export function LinksSection({ links, ...panel }: { links: Link[] } & PanelProps) {
  const { t, linked } = useWords()
  if (!links.length) return null
  return (
    <Section title={t('works_with')}>
      <ul className={styles['rows']}>
        {[...Map.groupBy(links, ({ label }) => linked(label))].map(([label, same]) => (
          <li key={label}>
            <span className={styles['quiet']}>{label}</span>
            <div className={styles['targets']}>
              {same.map(({ kind, id }) => (
                <Target key={`${kind} ${id}`} kind={kind} id={id} {...panel} />
              ))}
            </div>
          </li>
        ))}
      </ul>
    </Section>
  )
}

interface MemberProps {
  name: string
  type: Text
  labels?: Labels
  facts?: (string | false | null)[]
  description?: string | null
  expression?: string | null
  /** What else belongs to it. */
  children?: ReactNode
}
/** A field, input or argument: its name and type, and below what else is known. */
export function Member(props: MemberProps) {
  const { say, called } = useWords()
  const facts = props.facts?.filter(Boolean).join(' · ')
  return (
    <li className={styles['member']}>
      <code>{props.name}</code>
      <span className={styles['quiet']}>{say(props.type)}</span>
      {props.labels && called(props.name, props.labels) && <span className={styles['called']}>{called(props.name, props.labels)}</span>}
      {facts && <p>{facts}</p>}
      {props.expression && <code className={styles['expression']}>{props.expression}</code>}
      {props.description && <p>{props.description}</p>}
      {props.children && <div className={styles['inside']}>{props.children}</div>}
    </li>
  )
}
