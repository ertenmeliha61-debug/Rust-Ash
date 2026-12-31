import type { Action, Blueprint, Domain, ReactorStep, Resource } from '../../blueprint.ts'
import type { Model } from '../../lib/model.ts'
import { curve, noDrawing, pair, stack, type Box, type Drawing, type SizeOf } from './drawing.ts'

export type Topic =
  | { id: string; kind: 'app'; app: Blueprint['app']; inside: Topic[] }
  | { id: string; kind: 'domain'; domain: Domain; inside: Topic[] }
  | { id: string; kind: 'resource'; resource: Resource; inside: Topic[] }
  | { id: string; kind: 'action'; action: Action; inside: [] }

const COLUMN_GAP = 52
/** Between two actions of a resource, and additionally between two resources and two domains. */
const ROW_GAP = 1
const GROUP_GAP = [0, 20, 10]

export const topicId = (kind: Topic['kind'], id: string) => `${kind}:${id}`

/** The whole tree, also what is collapsed. */
export function treeOf({ blueprint, resources, actionsOf }: Model): Topic {
  const topicOf = (resource: Resource): Topic => ({
    id: topicId('resource', resource.id),
    kind: 'resource',
    resource,
    inside: (actionsOf.get(resource.id) ?? []).map((action) => ({ id: topicId('action', action.id), kind: 'action', action, inside: [] })),
  })
  const domains: Topic[] = blueprint.domains.map((domain) => ({
    id: topicId('domain', domain.id),
    kind: 'domain',
    domain,
    inside: domain.resources.flatMap((id) => resources.get(id) ?? []).map(topicOf),
  }))
  const placed = new Set(blueprint.domains.flatMap((domain) => domain.resources))
  const others = blueprint.resources.filter((resource) => !placed.has(resource.id))
  if (others.length > 0) {
    const domain: Domain = { id: '', name: 'Without a domain', labels: {}, description: null, resources: others.map(({ id }) => id) }
    domains.push({ id: topicId('domain', ''), kind: 'domain', domain, inside: others.map(topicOf) })
  }
  return { id: 'app', kind: 'app', app: blueprint.app, inside: domains }
}

export const topicsOf = (topic: Topic): Topic[] => [topic, ...topic.inside.flatMap(topicsOf)]

/** An action that makes another one run: by a signal, or because its reactor has a step that calls it. */
export interface Call {
  id: string
  from: string
  to: string
  /** `null` for a call by a reactor. */
  signal: string | null
}
export function callsOf({ blueprint, reactors, actions }: Model): Call[] {
  const bySignal = blueprint.signals.flatMap((signal) =>
    signal.emitted_by.flatMap((from) =>
      signal.heard_by.map(({ action: to, listener }) => ({ id: `${signal.id}:${from}:${listener}:${to}`, from, to, signal: signal.id })),
    ),
  )
  const byReactor = blueprint.actions.flatMap((action) => {
    const used = action.stages.flatMap((stage) => stage.steps.flatMap((step) => step.links)).filter(({ kind }) => kind === 'reactor')
    const called = used.flatMap(({ id }) => (reactors.get(id)?.steps ?? []).flatMap(actionsIn))
    return [...new Set(called)].map((to) => ({ id: `${action.id}:calls:${to}`, from: action.id, to, signal: null }))
  })
  return [...bySignal, ...byReactor].filter(({ from, to }) => actions.has(from) && actions.has(to) && from !== to)
}
export const actionsIn = (step: ReactorStep): string[] => [
  ...step.links.filter(({ kind }) => kind === 'action').map(({ id }) => id),
  ...step.branches.flatMap((branch) => branch.steps.flatMap(actionsIn)),
]
/** One for all that hear it. */
export const callLabelId = (call: Call) => `signal:${call.signal}:${call.from}`

/** From left to right, each topic in the middle of what is inside of it. Nothing of a collapsed topic is placed. */
export function layoutMap(tree: Topic, calls: Call[], collapsed: ReadonlySet<string>, sizeOf: SizeOf): Drawing {
  const drawing = noDrawing()
  const insideOf = (topic: Topic): Topic[] => (collapsed.has(topic.id) ? [] : topic.inside)

  const widths: number[] = []
  const measure = (topic: Topic, depth: number) => {
    widths[depth] = Math.max(widths[depth] ?? 0, sizeOf(topic.id).width)
    for (const child of insideOf(topic)) measure(child, depth + 1)
  }
  measure(tree, 0)
  const columns = widths.map((_, depth) => widths.slice(0, depth).reduce((x, width) => x + width + COLUMN_GAP, 0))

  let free = 0
  const boxes = new Map<string, Box>()
  /** Gives back the middle of the topic. */
  const place = (topic: Topic, depth: number): number => {
    const { width, height } = sizeOf(topic.id)
    const start = free
    const middles = insideOf(topic).map((child, index) => {
      if (index > 0) free += GROUP_GAP[depth + 1] ?? 0
      return place(child, depth + 1)
    })
    let middle = middles.length > 0 ? (middles[0]! + middles.at(-1)!) / 2 : start + height / 2
    // A topic that is higher than what is inside of it needs its own room.
    const missing = start + height / 2 - middle
    if (missing > 0) {
      for (const child of insideOf(topic)) lower(child, missing)
      middle += missing
    }
    free = Math.max(free, middle + height / 2 + ROW_GAP)
    const box = { x: columns[depth]!, y: middle - height / 2, width, height }
    boxes.set(topic.id, box)
    return middle
  }
  const lower = (topic: Topic, by: number) => {
    boxes.get(topic.id)!.y += by
    for (const child of insideOf(topic)) lower(child, by)
  }
  place(tree, 0)
  for (const topic of topicsOf(tree)) {
    const box = boxes.get(topic.id)
    if (box) drawing.parts.push({ id: topic.id, ...box })
  }

  const link = (topic: Topic) => {
    const from = boxes.get(topic.id)!
    for (const child of insideOf(topic)) {
      const to = boxes.get(child.id)!
      const start = { x: from.x + from.width, y: from.y + from.height / 2 }
      const end = { x: to.x, y: to.y + to.height / 2 }
      // The curves of one column all turn at the same place, also when the topics have different widths.
      const turn = { x: to.x - COLUMN_GAP, y: start.y }
      const path = `${curve([turn, end], 'x').replace('M', `M ${pair(start.x, start.y)} L`)}`
      drawing.lines.push({ id: `${topic.id}>${child.id}`, kind: 'tree', path, ends: [], of: [] })
      link(child)
    }
  }
  link(tree)
  placeCalls(drawing, tree, calls, boxes, sizeOf)
  return drawing
}

/** Calls go around the right side of the tree. An action that is not visible is represented by what it is inside of. */
function placeCalls(drawing: Drawing, tree: Topic, calls: Call[], boxes: Map<string, Box>, sizeOf: SizeOf) {
  const shown = new Map<string, string>()
  const find = (topic: Topic, visible: string) => {
    const own = boxes.has(topic.id) ? topic.id : visible
    shown.set(topic.id, own)
    for (const child of topic.inside) find(child, own)
  }
  find(tree, tree.id)

  // They only turn where no names are.
  const edge = Math.max(...[...boxes.values()].map((box) => box.x + box.width)) + 16
  const arcs = calls.flatMap((call) => {
    const [from, to] = [shown.get(topicId('action', call.from)), shown.get(topicId('action', call.to))]
    if (!from || !to || from === to) return []
    const [a, b] = [boxes.get(from)!, boxes.get(to)!]
    const start = { x: a.x + a.width + 4, y: a.y + a.height / 2 }
    const end = { x: b.x + b.width + 4, y: b.y + b.height / 2 }
    return [{ call, start, end }]
  })

  // The name of a signal is next to the action that emits it, and in front of the curves to those that hear it.
  const named = [...new Map(arcs.filter(({ call }) => call.signal).map((arc) => [callLabelId(arc.call), arc]))]
  named.sort(([, a], [, b]) => a.start.y - b.start.y)
  const sizes = named.map(([id]) => sizeOf(id))
  const places = stack(named.map(([, { start }], at) => ({ wanted: start.y - sizes[at]!.height / 2, height: sizes[at]!.height })), -Infinity, 2)
  const labels = new Map<string, Box>()
  named.forEach(([id, { call, start }], at) => {
    const box = { x: edge, y: places[at]!, ...sizes[at]! }
    labels.set(id, box)
    drawing.parts.push({ id, ...box })
    drawing.lines.push({
      id: `${id}:emit`,
      kind: 'signal',
      path: `M ${pair(start.x, start.y)} L ${pair(edge - 12, start.y)} L ${pair(edge, box.y + box.height / 2)}`,
      ends: [{ shape: 'dot', angle: 0, ...start }],
      of: [call.from, call.signal!],
    })
  })

  const turn = Math.max(edge, ...[...labels.values()].map((box) => box.x + box.width + 8))
  for (const { call, start, end } of arcs) {
    const label = call.signal ? labels.get(callLabelId(call)) : undefined
    const from = label ? { x: label.x + label.width, y: label.y + label.height / 2 } : start
    const reach = turn + 24 + Math.min(120, Math.abs(end.y - from.y) * 0.2)
    // A curve gets to three quarters of where its handles are.
    drawing.reach = Math.max(drawing.reach ?? 0, (reach - turn) * 0.75 + 8)
    drawing.lines.push({
      id: call.id,
      kind: call.signal ? 'signal' : 'call',
      path: `M ${pair(from.x, from.y)} L ${pair(turn, from.y)} C ${pair(reach, from.y)} ${pair(reach, end.y)} ${pair(turn, end.y)} L ${pair(end.x, end.y)}`,
      ends: [...(label ? [] : [{ shape: 'dot' as const, angle: 0, ...from }]), { shape: 'arrow', angle: 180, ...end }],
      of: [call.from, call.to, ...(call.signal ? [call.signal] : [])],
    })
  }
}
