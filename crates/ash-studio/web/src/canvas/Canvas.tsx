import { Panel, ReactFlow, ReactFlowProvider, ViewportPortal, useReactFlow, useViewport, type Node, type Viewport } from '@xyflow/react'
import '@xyflow/react/dist/base.css'
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type UIEvent } from 'react'
import { useWords } from '../i18n/index.tsx'
import { boundsOf, type Box, type Drawing, type End } from './layout/drawing.ts'
import { Icon } from './Icon.tsx'
import type { Elements } from './useSizes.tsx'
import { useView } from './view.ts'
import styles from './Canvas.module.css'

export interface Room {
  width: number
  height: number
}
interface Props {
  drawing: Drawing
  elements: Elements
  /** What is seen first. */
  start: (bounds: Box, room: Room) => Viewport
  /** The part that stays where it is when the drawing changes. */
  anchor?: string | null
  children?: ReactNode
}

const MARGIN = 32
/** Around what is selected. */
const NEAR = 20
/** The controls are below everything. */
const FOOT = 32
/** Of a movement, in milliseconds. */
const pace = () => (matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 200)

/** What is smaller than this is hard to read. One can still zoom out to see everything. */
const READABLE = 0.9

/** Everything when that can be read. Otherwise from the top left, and in the middle when only the height is missing. */
export function readable(bounds: Box, room: Room): Viewport {
  const all = fitted(bounds, room, READABLE)
  if (all) return all
  const rest = room.width - bounds.width * READABLE
  return { zoom: READABLE, x: Math.max(MARGIN, rest / 2) - bounds.x * READABLE, y: MARGIN - bounds.y * READABLE }
}

/** Everything in the middle when it fits at `least` or more. `null` when it does not. */
export function fitted({ x, y, width, height }: Box, room: Room, least: number): Viewport | null {
  const zoom = Math.min(1, (room.width - 2 * MARGIN) / width, (room.height - 2 * MARGIN - FOOT) / height)
  if (zoom < least) return null
  return { zoom, x: room.width / 2 - (x + width / 2) * zoom, y: (room.height - FOOT) / 2 - (y + height / 2) * zoom }
}

/** Where a drawing is shown. It can be moved and zoomed, and nothing on it can be moved. */
export function Canvas(props: Props) {
  const box = useRef<HTMLDivElement>(null)
  const [room, setRoom] = useState<Room | null>(null)

  useLayoutEffect(() => {
    const element = box.current!
    const measure = () => setRoom({ width: element.clientWidth, height: element.clientHeight })
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    return () => observer.disconnect()
  }, [])

  // React Flow does not hear a swipe over the buttons that lie on the canvas. The browser would take it for "back".
  useEffect(() => {
    const element = box.current!
    const onWheel = (event: WheelEvent) => {
      if (event.defaultPrevented) return
      event.preventDefault()
      element.querySelector('.react-flow__pane')?.dispatchEvent(new WheelEvent('wheel', event))
    }
    // Those of React are passive, and can not prevent anything.
    element.addEventListener('wheel', onWheel, { passive: false })
    return () => element.removeEventListener('wheel', onWheel)
  }, [])

  return (
    <div ref={box} className={styles['canvas']}>
      {room && (
        <ReactFlowProvider>
          <Flow {...props} room={room} />
        </ReactFlowProvider>
      )}
    </div>
  )
}

const Placed = ({ data }: { data: { element: ReactNode } }) => data.element
const nodeTypes = { part: Placed }

function Flow({ drawing, elements, start, anchor, room, children }: Props & { room: Room }) {
  const { theme, selection, onSelect } = useView()
  const flow = useReactFlow()
  const [first] = useState(() => start(boundsOf(drawing), room))
  const nodes = useMemo(
    () =>
      drawing.parts.map(({ id, x, y, width, height }): Node => ({
        id,
        type: 'part',
        position: { x, y },
        width,
        height,
        data: { element: elements.get(id) },
        // Without it, React Flow ignores the pointer on nodes that can not be moved or selected.
        style: { pointerEvents: 'all' },
      })),
    [drawing, elements],
  )

  const before = useRef(drawing)
  useLayoutEffect(() => {
    const [old, now] = [before.current, drawing].map(({ parts }) => parts.find(({ id }) => id === anchor))
    before.current = drawing
    if (!old || !now) return
    const { x, y, zoom } = flow.getViewport()
    void flow.setViewport({ zoom, x: x + (old.x - now.x) * zoom, y: y + (old.y - now.y) * zoom })
  }, [drawing, anchor, flow])

  const area = useRef<HTMLDivElement>(null)
  const reveal = useCallback(
    (element: Element, others: Element[] = []) => {
      const part = element.getBoundingClientRect()
      const free = freeRoomOf(area.current!)
      // With what belongs to it, such as the way out of a step, when there is room for both.
      const all = [part, ...others.map((other) => other.getBoundingClientRect())]
      const [left, right] = [Math.min(...all.map((box) => box.left)), Math.max(...all.map((box) => box.right))]
      const { left: from, right: to } = right - left <= free.right - free.left - 2 * NEAR ? { left, right } : part
      const x = missing(from, to, free.left, free.right)
      const y = missing(part.top, part.bottom, free.top, free.bottom)
      if (x === 0 && y === 0) return
      const viewport = flow.getViewport()
      void flow.setViewport({ ...viewport, x: viewport.x + x, y: viewport.y + y }, { duration: pace(), interpolate: 'linear' })
    },
    [flow],
  )
  // The inspector covers a part of the canvas when something is selected.
  useEffect(() => {
    if (!selection) return
    const selected = [...area.current!.querySelectorAll('.react-flow__node [aria-pressed="true"]')]
    const element = selected.find((element) => element === document.activeElement) ?? selected[0]
    if (element) reveal(element, selected)
  }, [selection, room, reveal])
  // The browser scrolls to what gets the focus by keyboard, but only the viewport may move.
  const onScroll = ({ target }: UIEvent) => {
    const element = target as Element
    if (element.scrollTop === 0 && element.scrollLeft === 0) return
    element.scrollTo(0, 0)
    if (element.contains(document.activeElement)) reveal(document.activeElement!)
  }

  return (
    <ReactFlow
      ref={area}
      className={styles['flow']}
      nodes={nodes}
      nodeTypes={nodeTypes}
      defaultViewport={first}
      forceColorMode={theme}
      minZoom={0.1}
      maxZoom={2}
      panOnScroll
      panOnScrollSpeed={1}
      zoomOnDoubleClick={false}
      nodesDraggable={false}
      nodesConnectable={false}
      nodesFocusable={false}
      elementsSelectable={false}
      deleteKeyCode={null}
      selectionKeyCode={null}
      multiSelectionKeyCode={null}
      onPaneClick={() => onSelect(null)}
      onScrollCapture={onScroll}
    >
      <ViewportPortal>
        <Backdrop drawing={drawing} selected={selection && ('step' in selection ? selection.step : selection.id)} />
      </ViewportPortal>
      <Controls onFit={() => void flow.setViewport(fitted(boundsOf(drawing), room, 0) ?? first, { duration: pace() })} />
      {children}
    </ReactFlow>
  )
}

/** The part of the canvas that is not under the inspector, which is next to it on the page. */
function freeRoomOf(area: Element) {
  const { left, top, right, bottom } = area.getBoundingClientRect()
  const cover = area.parentElement?.nextElementSibling?.getBoundingClientRect()
  if (!cover) return { left, top, right, bottom }
  const isBeside = cover.left > (left + right) / 2 || cover.width < (right - left) / 2
  return isBeside ? { left, top, right: Math.min(right, cover.left), bottom } : { left, top, right, bottom: Math.min(bottom, cover.top) }
}

/** How far something has to move to be inside. */
function missing(start: number, end: number, from: number, to: number) {
  if (start < from + NEAR) return from + NEAR - start
  if (end > to - NEAR) return Math.max(to - NEAR - end, from + NEAR - start)
  return 0
}

/** Frames and lines, behind all parts. */
function Backdrop({ drawing: { frames, lines }, selected }: { drawing: Drawing; selected: string | null }) {
  return (
    <svg className={styles['backdrop']} aria-hidden="true">
      {frames.map(({ id, kind, x, y, width, height }) => (
        <rect key={id} data-kind={kind} x={x} y={y} width={width} height={height} rx={kind === 'transaction' || kind === 'reactor' ? 12 : 8} />
      ))}
      {lines.map(({ id, kind, path, ends, of }) => (
        <g key={id} data-kind={kind} data-active={(selected !== null && of.includes(selected)) || undefined}>
          <path d={path} />
          {ends.map((end) => (
            <EndMark key={`${end.shape} ${end.x} ${end.y}`} {...end} />
          ))}
        </g>
      ))}
    </svg>
  )
}

const ENDS = { arrow: 'M -5 -4 L 0 0 L -5 4', one: 'M -8 -5 L -8 5', many: 'M 0 -6 L -10 0 L 0 6' }

function EndMark({ shape, x, y, angle }: End) {
  if (shape === 'dot') return <circle cx={x} cy={y} r={2.5} />
  return <path className={styles['end']} d={ENDS[shape]} transform={`translate(${x} ${y}) rotate(${angle})`} />
}

function Controls({ onFit }: { onFit: () => void }) {
  const { t } = useWords()
  const { zoomIn, zoomOut, zoomTo } = useReactFlow()
  const { zoom } = useViewport()
  const duration = pace()
  return (
    <Panel position="bottom-left" className={styles['controls']!}>
      <button type="button" aria-label={t('zoom_out')} title={t('zoom_out')} onClick={() => zoomOut({ duration })}>
        <Icon name="minus" />
      </button>
      <button type="button" className={styles['zoom']} title={t('actual_size')} onClick={() => zoomTo(1, { duration })}>
        {Math.round(zoom * 100)}%
      </button>
      <button type="button" aria-label={t('zoom_in')} title={t('zoom_in')} onClick={() => zoomIn({ duration })}>
        <Icon name="plus" />
      </button>
      <button type="button" aria-label={t('show_everything')} title={t('show_everything')} onClick={onFit}>
        <Icon name="fit" />
      </button>
    </Panel>
  )
}
