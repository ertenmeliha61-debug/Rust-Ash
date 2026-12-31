import type { LogicKind, LogicNode } from '../blueprint.ts'
import { Icon } from '../canvas/Icon.tsx'
import { useWords } from '../i18n/index.tsx'
import { nameOf } from '../lib/model.ts'
import type { PanelProps } from '../panels/parts.tsx'
import { TypeMark } from '../panels/TypeMark.tsx'
import styles from './Outline.module.css'

const ICONS: Record<LogicKind, Parameters<typeof Icon>[0]['name'] | null> = {
  condition: 'conditional',
  choice: 'conditional',
  loop: 'retry',
  read: 'read',
  write: 'write',
  call: 'function',
  hook: 'hook',
  set: 'change',
  compute: 'compute',
  fail: 'fail',
  return: 'return',
  sql: 'resource',
  cache: 'cache',
  limit: 'limit',
  lock: 'lock',
  job: 'job',
  mail: 'mail',
  remote: 'remote',
  clause: null,
  unseen: 'unseen',
}

/** What functions and SQL statements do, line by line. What happens in a case, a loop or another function is further to the right. */
export function Outline({ nodes, ...panel }: { nodes: LogicNode[] } & PanelProps) {
  return (
    <ul className={styles['list']}>
      {nodes.map((node) => (
        <li key={node.id}>
          <Line node={node} {...panel} />
          {node.branches.map((branch, at) => (
            <Branch key={at} {...branch} isOneOfSeveral={node.branches.length > 1} {...panel} />
          ))}
        </li>
      ))}
    </ul>
  )
}

function Line({ node: { id, kind, title, code, note, failure, links, source }, model, onSelect, onNavigate }: { node: LogicNode } & PanelProps) {
  const { t, show } = useWords()
  const icon = ICONS[kind]
  const action = links.map((link) => link.kind === 'action' && model.actions.get(link.id)).find((action) => !!action)
  const other = links.find((link) => (link.kind === 'resource' ? model.resources : link.kind === 'signal' ? model.signals : null)?.has(link.id))
  const open = action
    ? () => onNavigate({ view: 'action', id: action.id })
    : other && (() => onSelect({ kind: other.kind as 'resource' | 'signal', id: other.id }))
  return (
    // An exit begins at the middle of the line, which is not as high as the row of a step.
    <div className={styles['line']} data-kind={kind} data-row={failure ? id : undefined} data-lift="8">
      {action ? <TypeMark type={action.type} /> : icon && <Icon name={icon} />}
      <div className={styles['text']}>
        <p title={source ? `${source.file}:${source.line}` : undefined}>
          {open ? (
            <button type="button" className={styles['open']} title={action && t('open_named', { name: nameOf(action, model) })} onClick={open}>
              {show(title)}
            </button>
          ) : (
            <span className={styles['title']}>{show(title)}</span>
          )}
          {code && (
            <>
              <Gap />
              <code>{code}</code>
            </>
          )}
          {failure && (
            <>
              <Gap />
              <strong>{failure.status}</strong>
            </>
          )}
        </p>
        {note && <p className={styles['note']}>{show(note)}</p>}
      </div>
    </div>
  )
}

/** A wide space, that is not there when a new line begins. */
const Gap = () => <span className={styles['gap']}> </span>

/** Longer names of cases are on a line of their own. */
const SHORT = 18

function Branch({ label, nodes, isOneOfSeveral, ...panel }: LogicNode['branches'][number] & { isOneOfSeveral: boolean } & PanelProps) {
  const { t, say, show } = useWords()
  // A short case is a single line, so that they can be compared like the rows of a table.
  const isShort = label !== null && say(label).length <= SHORT && nodes.length < 2 && !nodes[0]?.branches.length && !nodes[0]?.note
  return (
    <div className={styles['branch']} data-short={isShort || undefined} data-inner={(!isShort && isOneOfSeveral) || undefined}>
      {label !== null && <p className={styles['label']}>{typeof label === 'string' ? <code>{label}</code> : show(label)}</p>}
      {nodes.length > 0 ? <Outline nodes={nodes} {...panel} /> : <p className={styles['nothing']}>{t('does_nothing')}</p>}
    </div>
  )
}
