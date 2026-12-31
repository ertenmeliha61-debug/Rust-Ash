import type { Trigger } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import { Icon } from './Icon.tsx'
import styles from './StartMark.module.css'

/** Says that an action starts by itself, and when. */
export function StartMark({ triggers }: { triggers: Trigger[] }) {
  const { t, say } = useWords()
  if (!triggers.length) return null
  const text = t('starts', { when: { it: triggers.map(({ title }) => say(title)).join(' · ') } })
  return (
    <span className={styles['mark']} role="img" aria-label={text} title={text}>
      <Icon name={triggers[0]!.kind} />
    </span>
  )
}
