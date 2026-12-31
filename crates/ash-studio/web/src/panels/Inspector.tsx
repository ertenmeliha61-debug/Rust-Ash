import { useEffect, useRef } from 'react'
import { useWords } from '../i18n/index.tsx'
import type { Selected } from '../lib/selected.ts'
import { ActionPanel } from './ActionPanel.tsx'
import { Icon } from './Icon.tsx'
import styles from './Inspector.module.css'
import type { PanelProps } from './parts.tsx'
import { ReactorStepPanel } from './ReactorStepPanel.tsx'
import { ResourcePanel } from './ResourcePanel.tsx'
import { SignalPanel } from './SignalPanel.tsx'
import { StepPanel } from './StepPanel.tsx'

/** Everything about what is selected. It is above the canvas, and gives the focus back when it goes away. */
export function Inspector({ selected, onClose, ...panel }: { selected: Selected; onClose: () => void } & PanelProps) {
  const { t } = useWords()
  const body = useRef<HTMLElement>(null)
  const opener = useRef<Element>(document.activeElement)
  const id = idOf(selected)

  useEffect(() => {
    body.current?.scrollTo?.(0, 0)
  }, [id])
  useEffect(() => {
    const own = body.current
    return () => {
      const focused = document.activeElement
      const lost = !focused || focused === document.body || own?.contains(focused)
      if (lost && opener.current instanceof HTMLElement) opener.current.focus()
    }
  }, [])

  return (
    <aside ref={body} className={styles['inspector']} aria-label={t('details')}>
      <button type="button" className={styles['close']} title={`${t('close')} (Esc)`} aria-label={t('close')} onClick={onClose}>
        <Icon name="close" />
      </button>
      <Panel key={id} selected={selected} {...panel} />
    </aside>
  )
}

function idOf(selected: Selected): string {
  switch (selected.kind) {
    case 'action':
      return selected.action.id
    case 'resource':
      return selected.resource.id
    case 'signal':
      return selected.signal.id
    default:
      return selected.step.id
  }
}

function Panel({ selected, ...panel }: { selected: Selected } & PanelProps) {
  switch (selected.kind) {
    case 'action':
      return <ActionPanel action={selected.action} {...panel} />
    case 'resource':
      return <ResourcePanel resource={selected.resource} {...panel} />
    case 'signal':
      return <SignalPanel signal={selected.signal} {...panel} />
    case 'step':
      return <StepPanel action={selected.action} stage={selected.stage} step={selected.step} {...panel} />
    case 'reactor-step':
      return <ReactorStepPanel reactor={selected.reactor} step={selected.step} {...panel} />
  }
}
