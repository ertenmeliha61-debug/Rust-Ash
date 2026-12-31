import { useWords } from '../i18n/index.tsx'
import { Icon } from './Icon.tsx'
import styles from './UnseenMark.module.css'

/** Says that a logic is not shown completely, and in how many places. The `short` one has only room for the icon. */
export function UnseenMark({ count, short = false }: { count: number; short?: boolean }) {
  const { t } = useWords()
  if (count === 0) return null
  const text = count === 1 ? t('one_unseen') : t('several_unseen', { count })
  return (
    <span className={styles['mark']} data-short={short || undefined} role="img" aria-label={text} title={text}>
      <Icon name="unseen" />
      {!short && t('partly_shown')}
    </span>
  )
}
