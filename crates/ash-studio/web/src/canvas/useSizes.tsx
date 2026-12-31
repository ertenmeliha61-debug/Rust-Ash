import { useCallback, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import { useWords, type LanguageId } from '../i18n/index.tsx'
import { usePage } from '../lib/page.tsx'
import type { Size, SizeOf } from './layout/drawing.ts'
import styles from './Canvas.module.css'

export type Elements = ReadonlyMap<string, ReactNode>

/** Only when there is little room, the sizes depend on it. */
const MOST = 584
/** How much room there is for a card, up to the size that it has anyway. */
function useRoom(): number {
  const { frame } = usePage()
  const subscribe = useCallback(
    (listener: () => void) => {
      if (!frame) {
        addEventListener('resize', listener)
        return () => removeEventListener('resize', listener)
      }
      const observer = new ResizeObserver(listener)
      observer.observe(frame)
      return () => observer.disconnect()
    },
    [frame],
  )
  return useSyncExternalStore(subscribe, () => Math.min(frame?.clientWidth ?? innerWidth, MOST))
}

const UNKNOWN: Size = { width: 0, height: 0, rows: new Map() }

/**
 * Renders the elements once in each language where nobody sees them, to know their sizes. That happens before the browser paints, so a
 * layout is never seen without them. The places of rows are those of the parts with `data-row`, or `data-lift` pixels above them.
 */
export function useSizes(elements: Elements): { sizeOf: SizeOf; ruler: ReactNode } {
  const { language } = useWords()
  const room = useRoom()
  const [measured, setMeasured] = useState<{ elements: Elements; language: LanguageId; room: number; sizes: Map<string, Size> } | null>(null)
  const isMeasured = measured?.elements === elements && measured.language === language && measured.room === room
  const ruler = useRef<HTMLDivElement>(null)

  useLayoutEffect(() => {
    if (!ruler.current || isMeasured) return
    const sizes = new Map<string, Size>()
    for (const item of ruler.current.children) {
      const { top, width, height } = item.getBoundingClientRect()
      const rows = [...item.querySelectorAll<HTMLElement>('[data-row]')]
      sizes.set((item as HTMLElement).dataset['id']!, {
        width: Math.ceil(width),
        height: Math.ceil(height),
        rows: new Map(rows.map((row) => [row.dataset['row']!, row.getBoundingClientRect().top - top - Number(row.dataset['lift'] ?? 0)])),
      })
    }
    setMeasured({ elements, language, room, sizes })
  }, [elements, language, room, isMeasured])

  const sizes = measured?.sizes
  return {
    sizeOf: useCallback((id) => sizes?.get(id) ?? UNKNOWN, [sizes]),
    ruler: !isMeasured && (
      <div ref={ruler} className={styles['ruler']} aria-hidden="true" inert>
        {[...elements].map(([id, element]) => (
          <div key={id} data-id={id}>
            {element}
          </div>
        ))}
      </div>
    ),
  }
}
