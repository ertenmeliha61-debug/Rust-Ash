import dagre from '@dagrejs/dagre'
import type { Reactor, ReactorStep } from '../../blueprint.ts'
import { add, bandsOf, boundsOf, curve, noDrawing, route, type Box, type Drawing, type Point, type SizeOf } from './drawing.ts'

const PADDING = 20
const BRANCH_PADDING = 12
const BRANCH_LABEL = 32
/** A line does not bend for so few pixels. */
const NEARLY = 12
const EMPTY_BRANCH = { width: 120, height: 8 }

export interface Graph extends Drawing {
  width: number
  height: number
}

export const reactorIds = {
  head: (at: string) => `${at}/head`,
  input: (at: string, name: string) => `${at}/input/${name}`,
  step: (at: string, step: string) => `${at}/step/${step}`,
  branch: (at: string, step: string, index: number) => `${at}/branch/${step}/${index}`,
}

/** The steps of a reactor from top to bottom, in a frame that starts at 0, 0. `at` is a prefix for all ids. */
export function layoutReactor(at: string, reactor: Reactor, sizeOf: SizeOf): Graph {
  const head = sizeOf(reactorIds.head(at))
  const graph = layoutSteps(at, reactor.steps, sizeOf, reactor.inputs.map((input) => input.name))
  const width = Math.max(head.width, graph.width) + 2 * PADDING
  const height = PADDING + head.height + 16 + graph.height + PADDING
  const drawing: Drawing = {
    parts: [{ id: reactorIds.head(at), x: PADDING, y: PADDING - 4, width: width - 2 * PADDING, height: head.height }],
    lines: [],
    frames: [{ id: at, kind: 'reactor', x: 0, y: 0, width, height }],
  }
  add(drawing, graph, (width - graph.width) / 2, PADDING + head.height + 16)
  return { ...drawing, width, height }
}

/** The inputs that a step uses, itself or in one of its branches. */
const inputsOf = (step: ReactorStep): string[] => [
  ...step.arguments.filter((argument) => argument.from === 'input').map((argument) => argument.text.split('.')[0]!),
  ...step.branches.flatMap((branch) => branch.steps.flatMap(inputsOf)),
]

function layoutSteps(at: string, steps: ReactorStep[], sizeOf: SizeOf, inputs: string[] = []): Graph {
  if (steps.length + inputs.length === 0) return { ...noDrawing(), ...EMPTY_BRANCH }
  const graph = new dagre.graphlib.Graph()
  graph.setGraph({ rankdir: 'TB', rankalign: 'top', nodesep: 24, ranksep: 36, edgesep: 16 })
  const known = new Set(steps.map((step) => step.id))
  const inner = new Map(steps.map((step) => [step.id, layoutStep(at, step, sizeOf)]))

  // Something above all inputs keeps them together at the top.
  if (inputs.length > 0) graph.setNode('top', { width: 0, height: 0 })
  for (const name of inputs) {
    const { width, height } = sizeOf(reactorIds.input(at, name))
    graph.setNode(`input:${name}`, { width, height })
    graph.setEdge('top', `input:${name}`, { weight: 100 })
  }
  for (const step of steps) {
    const { width, height } = inner.get(step.id)!
    graph.setNode(step.id, { width, height })
  }
  for (const step of steps) {
    for (const before of step.after) if (known.has(before)) graph.setEdge(before, step.id, { weight: 2 })
    for (const name of new Set(inputsOf(step))) if (inputs.includes(name)) graph.setEdge(`input:${name}`, step.id, { weight: 1 })
  }
  dagre.layout(graph)

  const drawing = noDrawing()
  const box = (id: string) => {
    const { x, y, width, height } = graph.node(id) as Box
    return { x: x - width / 2, y: y - height / 2, width, height }
  }
  const bands = bandsOf(graph.nodes().filter((id) => id !== 'top').map(box), 'y')
  const xs: number[] = []
  for (const name of inputs) drawing.parts.push({ id: reactorIds.input(at, name), ...box(`input:${name}`) })
  for (const step of steps) {
    const { x, y } = box(step.id)
    add(drawing, inner.get(step.id)!, x, y)
  }
  for (const { v, w } of graph.edges()) {
    if (v === 'top') continue
    const [from, to] = [box(v), box(w)]
    const between = ((graph.edge(v, w) as { points?: Point[] }).points ?? []).slice(1, -1)
    const end = { x: to.x + to.width / 2, y: to.y }
    const start = { x: from.x + from.width / 2, y: from.y + from.height }
    const straight = between.map(({ x, y }) => ({ x: [start.x, end.x].find((other) => Math.abs(other - x) <= NEARLY) ?? x, y }))
    const points = route(start, straight, end, bands, 'y')
    xs.push(...points.map(({ x }) => x))
    const data = v.startsWith('input:')
    drawing.lines.push({
      id: `${at}/${v}>${w}`,
      kind: data ? 'data' : 'flow',
      path: curve(points, 'y'),
      ends: [{ shape: 'arrow', angle: 90, ...end }],
      of: data ? [w] : [v, w],
    })
  }
  // Lines can be further to the side than all steps.
  const bounds = boundsOf(drawing)
  const left = Math.min(bounds.x, ...xs)
  const moved = noDrawing()
  add(moved, drawing, -left, -bounds.y)
  return { ...moved, width: Math.max(bounds.x + bounds.width, ...xs) - left, height: bounds.height }
}

/** A step without branches is only its card. Another one is a frame with a head, and its branches next to each other. */
function layoutStep(at: string, step: ReactorStep, sizeOf: SizeOf): Graph {
  const id = reactorIds.step(at, step.id)
  const card = sizeOf(id)
  if (step.branches.length === 0) {
    return { parts: [{ id, x: 0, y: 0, width: card.width, height: card.height }], lines: [], frames: [], width: card.width, height: card.height }
  }
  const branches = step.branches.map((branch, index) => ({
    id: reactorIds.branch(at, step.id, index),
    graph: layoutSteps(at, branch.steps, sizeOf),
  }))
  const widths = branches.map(({ id, graph }) => Math.max(graph.width, sizeOf(id).width) + 2 * BRANCH_PADDING)
  const inside = widths.reduce((sum, width) => sum + width, 0) + (branches.length + 1) * BRANCH_PADDING
  const width = Math.max(card.width, inside)
  const tallest = Math.max(...branches.map(({ graph }) => graph.height)) + BRANCH_LABEL + BRANCH_PADDING
  const height = card.height + tallest + BRANCH_PADDING

  const drawing: Drawing = {
    parts: [{ id, x: 0, y: 0, width, height }],
    lines: [],
    frames: [{ id, kind: 'step', x: 0, y: 0, width, height }],
  }
  let x = (width - inside) / 2 + BRANCH_PADDING
  branches.forEach(({ id, graph }, index) => {
    const own = widths[index]!
    drawing.frames.push({ id, kind: 'branch', x, y: card.height, width: own, height: tallest })
    drawing.parts.push({ id, x: x + BRANCH_PADDING, y: card.height + 6, width: own - 2 * BRANCH_PADDING, height: sizeOf(id).height })
    add(drawing, graph, x + (own - graph.width) / 2, card.height + BRANCH_LABEL)
    x += own + BRANCH_PADDING
  })
  return { ...drawing, width, height }
}
