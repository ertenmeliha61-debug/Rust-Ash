import type { ActionType } from '../blueprint.ts'
import { useWords } from '../i18n/index.tsx'
import styles from './TypeMark.module.css'

const SHAPES: Record<ActionType, string> = {
  read: 'M8 3.5a4.5 4.5 0 1 1 0 9a4.5 4.5 0 0 1 0-9Z',
  create: 'M8 3.5v9M3.5 8h9',
  update: 'M3 9.5c1.7-3.4 3.4-3.4 5-1.5s3.3 1.9 5-1.5',
  destroy: 'M4.5 4.5l7 7M11.5 4.5l-7 7',
  action: 'M5.5 3.8v8.4L12 8Z',
}

/** What an action does to the data, as a shape and a colour. */
export function TypeMark({ type }: { type: ActionType }) {
  const { t } = useWords()
  return (
    <svg className={styles['mark']} data-type={type} viewBox="0 0 16 16" role="img" aria-label={t(`type.${type}`)}>
      <path d={SHAPES[type]} />
    </svg>
  )
}
