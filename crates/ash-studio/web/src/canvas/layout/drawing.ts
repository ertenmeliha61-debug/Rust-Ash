/** What a layout gives back: everything on a canvas with its place, in one system of coordinates. */
export interface Drawing {
  parts: Part[]
  lines: Line[]
  frames: Frame[]
  /** How far lines go to the right of all parts. */
  reach?: number
}
export interface Box {
  x: number
  y: number
  width: number
  height: number
}
/** A place for one component. The component itself is known to the view, by the same id. */
export interface Part extends Box {
  id: string
}
export interface Frame extends Box {
  id: string
  kind: 'transaction' | 'reactor' | 'step' | 'branch'
}
export interface Line {
  id: string
  kind: 'flow' | 'exit' | 'link' | 'signal' | 'data' | 'call' | 'tree' | 'relation'
  path: string
  /** Where an arrow, a dot, or the end for one or many is drawn, and the direction in which the line goes there. */
  ends: End[]
  /** The ids of the things it belongs to. It stands out when one of them is selected. */
  of: string[]
}
export interface End extends Point {
  shape: 'arrow' | 'dot' | 'one' | 'many'
  /** In degrees, 0 is to the right. */
  angle: number
}
export interface Point {
  x: number
  y: number
}

/** The size of a component, and the places of the rows in it from its top. */
export interface Size {
  width: number
  height: number
  rows: ReadonlyMap<string, number>
}
export type SizeOf = (id: string) => Size

export const noDrawing = (): Drawing => ({ parts: [], lines: [], frames: [] })

export function add(to: Drawing, from: Drawing, x = 0, y = 0) {
  const move = <T extends Point>(item: T): T => ({ ...item, x: item.x + x, y: item.y + y })
  to.parts.push(...from.parts.map(move))
  to.frames.push(...from.frames.map(move))
  to.lines.push(...from.lines.map((line) => ({ ...line, path: movePath(line.path, x, y), ends: line.ends.map(move) })))
}

/** Paths only have commands with pairs of absolute coordinates. */
const movePath = (path: string, x: number, y: number) =>
  path.replace(/(-?[\d.]+) (-?[\d.]+)/g, (_, a: string, b: string) => pair(Number(a) + x, Number(b) + y))

const round = (value: number) => Math.round(value * 10) / 10
export const pair = (x: number, y: number) => `${round(x)} ${round(y)}`

export function boundsOf({ parts, frames, reach = 0 }: Drawing): Box {
  const boxes = [...parts, ...frames]
  if (boxes.length === 0) return { x: 0, y: 0, width: 0, height: 0 }
  const x = Math.min(...boxes.map((box) => box.x))
  const y = Math.min(...boxes.map((box) => box.y))
  return {
    x,
    y,
    width: Math.max(...boxes.map((box) => box.x + box.width)) + reach - x,
    height: Math.max(...boxes.map((box) => box.y + box.height)) - y,
  }
}

/** A soft curve through points, that leaves and arrives along the axis. */
export function curve(points: Point[], axis: 'x' | 'y') {
  return points
    .map((to, at) => {
      const from = points[at - 1]
      if (!from) return `M ${pair(to.x, to.y)}`
      const [x, y] = [(from.x + to.x) / 2, (from.y + to.y) / 2]
      return axis === 'x'
        ? `C ${pair(x, from.y)} ${pair(x, to.y)} ${pair(to.x, to.y)}`
        : `C ${pair(from.x, y)} ${pair(to.x, y)} ${pair(to.x, to.y)}`
    })
    .join(' ')
}

/** Where boxes are on the axis. Lines can only go to the side in the room between two of these bands. */
export function bandsOf(boxes: Box[], axis: 'x' | 'y') {
  const spans = boxes.map((box) => (axis === 'x' ? { from: box.x, to: box.x + box.width } : { from: box.y, to: box.y + box.height }))
  const bands: { from: number; to: number }[] = []
  for (const span of spans.sort((a, b) => a.from - b.from)) {
    const last = bands.at(-1)
    if (last && span.from <= last.to) last.to = Math.max(last.to, span.to)
    else bands.push(span)
  }
  return bands
}

/** The points of a curve that goes straight through all bands, at the places in `between`. */
export function route(from: Point, between: Point[], to: Point, bands: ReturnType<typeof bandsOf>, axis: 'x' | 'y'): Point[] {
  const forward = from[axis] <= to[axis]
  const edges = (point: Point) => {
    const band = bands.find((band) => point[axis] >= band.from - 1 && point[axis] <= band.to + 1)
    if (!band) return []
    const [first, last] = [{ ...point, [axis]: band.from }, { ...point, [axis]: band.to }]
    return forward ? [first, last] : [last, first]
  }
  return [from, ...edges(from).slice(1), ...between.flatMap(edges), ...edges(to).slice(0, 1), to]
}

/** Goes to the side, up or down in the lane at `lane`, and to the side again, with round corners. */
export function elbow(from: Point, to: Point, lane: number) {
  const [across, down] = [Math.sign(to.x - from.x), Math.sign(to.y - from.y)]
  if (Math.abs(to.y - from.y) < 1) return `M ${pair(from.x, from.y)} L ${pair(to.x, to.y)}`
  const r = Math.min(6, Math.abs(to.y - from.y) / 2)
  return [
    `M ${pair(from.x, from.y)}`,
    `L ${pair(lane - r * across, from.y)}`,
    `Q ${pair(lane, from.y)} ${pair(lane, from.y + r * down)}`,
    `L ${pair(lane, to.y - r * down)}`,
    `Q ${pair(lane, to.y)} ${pair(lane + r * across, to.y)}`,
    `L ${pair(to.x, to.y)}`,
  ].join(' ')
}

/** From the left side of something to the left side of something below it, around both. */
export function around(from: Point, to: Point, lane: number) {
  const r = 6
  return [
    `M ${pair(from.x, from.y)}`,
    `L ${pair(lane + r, from.y)}`,
    `Q ${pair(lane, from.y)} ${pair(lane, from.y + r)}`,
    `L ${pair(lane, to.y - r)}`,
    `Q ${pair(lane, to.y)} ${pair(lane + r, to.y)}`,
    `L ${pair(to.x, to.y)}`,
  ].join(' ')
}

/** Places things in a column as near as possible to where they want to be, in their order and without overlaps. */
export function stack(items: { wanted: number; height: number }[], top: number, gap: number) {
  let free = top
  return items.map(({ wanted, height }) => {
    const y = Math.max(wanted, free)
    free = y + height + gap
    return y
  })
}
