import type { Action, Failure, Link, LogicNode, Reactor, ReactorStep, Stage, Step } from '../../blueprint.ts'
import { nodesIn, shownLogic, type Model } from '../../lib/model.ts'
import { add, around, elbow, noDrawing, stack, type Drawing, type SizeOf } from './drawing.ts'
import { layoutReactor } from './reactor.ts'

export const SIDE = 200
/** From the top of a row, a pill or a card at the side to the middle of its first line. */
const FIRST_LINE = 21
const GAP = 32
const SIDE_GAP = 44
const FRAME_PADDING = 16
const FRAME_LABEL = 42
/** Between two things in a column at the side. */
const ITEM_GAP = 12
/** Between a signal and those that hear it, which are below it. */
const HEARD_GAP = 8
/** The lines between these are as far to the left of them. */
const HEARD_LANE = 16

/** All ways in which a stage ends the call with the same status and code. */
export interface Exit {
  id: string
  status: number
  code: Failure['code']
  messages: string[]
  steps: string[]
  /** Where in the card it happens: at one of the steps, or at a line in what its function does. */
  rows: { row: string; step: string }[]
}
/** Something else that takes part in a stage. */
export interface Beside {
  id: string
  kind: 'action' | 'resource' | 'signal'
  /** Several actions are together when they have the same to do with the same step. */
  targets: string[]
  labels: Link['label'][]
  steps: string[]
  /** The actions that hear it, for a signal. */
  heard: { id: string; action: string; listener: string }[]
}
export interface StagePlan {
  id: string
  stage: Stage
  exits: Exit[]
  beside: Beside[]
  reactors: { id: string; reactor: Reactor }[]
}

/** What Ash says for a code. The name of the code tells it already, in the language of the page. */
const USUAL: Record<string, string> = {
  required: 'is required',
  not_found: 'not found',
  conflict: 'it was changed in the meantime',
  forbidden: 'you are not allowed to do that',
  unauthenticated: 'sign in first',
  tenant_required: 'a tenant is required',
  too_many_requests: 'too many requests, try again later',
  unavailable: 'this does not work right now, try again later',
}

const unique = <T>(items: T[]) => [...new Set(items)]
/** Sentences are not the same objects, even when they say the same. */
const different = <T>(items: T[]) => [...new Map(items.map((item) => [JSON.stringify(item), item])).values()]
const inSteps = (steps: ReactorStep[]): LogicNode[] =>
  steps.flatMap((step) => [...nodesIn(step.logic), ...inSteps(step.branches.flatMap((branch) => branch.steps))])

/** The ways in which a step can end the call, from top to bottom. What is not in the card happens at the step. */
function failuresOf(step: Step, model: Model) {
  const at = (row: string, failure: Failure | null) => (failure ? [{ row, step: step.id, ...failure }] : [])
  const shown = new Set(nodesIn(shownLogic(step).nodes))
  const inside = nodesIn(step.logic).flatMap((node) => at(shown.has(node) ? node.id : step.id, node.failure))
  // What its function says is more exact than that it can fail at all.
  const own = at(step.id, step.failure).filter(({ message, status, code }) => message || !inside.some((other) => other.status === status && other.code === code))
  const ran = step.links.flatMap((link) => (link.kind === 'reactor' ? inSteps(model.reactors.get(link.id)?.steps ?? []) : []))
  return [
    ...own,
    ...ran.flatMap((node) => at(step.id, node.failure)),
    ...inside,
  ]
}

/** What is drawn for each stage, still without places. */
export function planOf(action: Action, model: Model): StagePlan[] {
  return action.stages.map((stage) => {
    const failures = stage.steps.flatMap((step) => failuresOf(step, model))
    const exits = [...Map.groupBy(failures, ({ status, code }) => `${status} ${code}`)].map(([key, same]) => ({
      id: `exit:${stage.id}:${key}`,
      status: same[0]!.status,
      code: same[0]!.code,
      messages: unique(same.flatMap(({ message, code }) => (message && message !== USUAL[code] ? [message] : []))),
      steps: unique(same.map(({ step }) => step)),
      rows: [...new Map(same.map(({ row, step }) => [row, { row, step }])).values()],
    }))
    const links = stage.steps.flatMap((step) => step.links.map((link) => ({ step: step.id, ...link })))
    const beside = [...Map.groupBy(links.filter(isBeside), ({ kind, id }) => `${kind}:${id}`)].map(([key, same]) => {
      const { kind, id: target } = same[0]!
      const heard = kind === 'signal' ? (model.signals.get(target)?.heard_by ?? []) : []
      return {
        id: `beside:${stage.id}:${key}`,
        kind,
        targets: [target],
        labels: different(same.map(({ label }) => label)),
        steps: unique(same.map(({ step }) => step)),
        heard: heard.map(({ action, listener }) => ({ id: `heard:${stage.id}:${target}:${listener}:${action}`, action, listener })),
      }
    })
    const together = [...Map.groupBy(beside, (one) => (one.kind === 'action' ? JSON.stringify([one.labels, one.steps]) : one.id)).values()]
    const reactors = unique(links.filter(({ kind }) => kind === 'reactor').map(({ id }) => id)).flatMap((id) => {
      const reactor = model.reactors.get(id)
      return reactor ? [{ id: `reactor:${stage.id}:${id}`, reactor }] : []
    })
    return {
      id: `stage:${stage.id}`,
      stage,
      exits,
      beside: together.map((same) => ({ ...same[0]!, targets: same.flatMap(({ targets }) => targets) })),
      reactors,
    }
  })
}
const isBeside = <T extends Link>(link: T): link is T & { kind: Beside['kind'] } => link.kind !== 'reactor'

/** The card that starts the spine. */
export const CALL = 'call'
/** The one that ends it. */
export const RETURN = 'return'
export const transactionId = (stage: Stage) => `transaction:${stage.id}`

/** Everything around a spine at x = 0: exits to the right of it, and what else takes part to the left. */
export function layoutLogic(plans: StagePlan[], sizeOf: SizeOf): Drawing {
  const drawing = noDrawing()
  const call = sizeOf(CALL)
  // All cards of the spine have the same width, which is smaller on phones.
  const spine = call.width
  drawing.parts.push({ id: CALL, x: -spine / 2, y: 0, width: spine, height: call.height })

  const graphs = new Map(plans.flatMap((plan) => plan.reactors.map(({ id, reactor }) => [id, layoutReactor(id, reactor, sizeOf)])))
  const plain = spine / 2 + (plans.some(({ stage }) => stage.in_transaction) ? FRAME_PADDING : 0)
  const column = plain + SIDE_GAP

  let bottom = call.height
  /** Where the columns at the sides end. */
  let left = 0
  let right = 0
  const goTo = (y: number) => {
    drawing.lines.push({ id: `spine:${y}`, kind: 'flow', path: `M 0 ${bottom} L 0 ${y}`, ends: [{ shape: 'arrow', x: 0, y, angle: 90 }], of: [] })
  }
  const belowAll = () => Math.max(bottom + GAP, left + ITEM_GAP, right + ITEM_GAP)

  for (const group of groupsOf(plans)) {
    const inTransaction = group[0]!.stage.in_transaction
    const widest = Math.max(0, ...group.flatMap((plan) => plan.reactors.map(({ id }) => graphs.get(id)!.width / 2 + FRAME_PADDING)))
    // A frame that is wider than the spine has the columns inside of it.
    const wide = inTransaction && widest > plain
    const half = wide ? Math.max(widest, column + reachOf(group) + FRAME_PADDING) : plain
    const top = wide ? belowAll() : bottom + GAP
    group.forEach((plan, index) => {
      const card = sizeOf(plan.id)
      const rowAt = (step: string | undefined) => card.rows.get(step ?? '') ?? 0
      let y = index === 0 ? (inTransaction ? top + FRAME_LABEL : top) : bottom + GAP
      // What is at the sides starts next to its row, below that of the stages before.
      if (plan.exits.length > 0) y = Math.max(y, right + ITEM_GAP - rowAt(plan.exits[0]!.rows[0]!.row))
      if (plan.beside.length > 0) y = Math.max(y, left + ITEM_GAP - rowAt(plan.beside[0]!.steps[0]))
      goTo(y)
      drawing.parts.push({ id: plan.id, x: -spine / 2, y, width: spine, height: card.height })
      bottom = y + card.height
      right = Math.max(right, placeExits(drawing, plan, (step) => y + rowAt(step), column, sizeOf))
      left = Math.max(left, placeBeside(drawing, plan, (step) => y + rowAt(step), -column, sizeOf))
      for (const { id } of plan.reactors) {
        const graph = graphs.get(id)!
        const start = graph.width / 2 > plain ? belowAll() : bottom + GAP
        goTo(start)
        add(drawing, graph, -graph.width / 2, start)
        bottom = start + graph.height
      }
    })
    if (inTransaction) {
      const end = (wide ? Math.max(bottom, left, right) : bottom) + FRAME_PADDING
      const id = transactionId(group[0]!.stage)
      drawing.frames.unshift({ id, kind: 'transaction', x: -half, y: top, width: 2 * half, height: end - top })
      drawing.parts.push({ id, x: -half + FRAME_PADDING, y: top + 10, width: 2 * (half - FRAME_PADDING), height: sizeOf(id).height })
      bottom = end
    }
  }
  goTo(bottom + GAP)
  drawing.parts.push({ id: RETURN, x: -spine / 2, y: bottom + GAP, width: spine, height: sizeOf(RETURN).height })
  return drawing
}

/** How much room the columns at the sides need. */
const reachOf = (group: StagePlan[]) => (group.some(({ beside, exits }) => beside.length + exits.length > 0) ? SIDE + HEARD_LANE : -SIDE_GAP)

/** Stages in a transaction follow each other, and are one group. All others are on their own. */
function groupsOf(plans: StagePlan[]) {
  const groups: StagePlan[][] = []
  for (const plan of plans) {
    const last = groups.at(-1)
    if (plan.stage.in_transaction && last?.[0]!.stage.in_transaction) last.push(plan)
    else groups.push([plan])
  }
  return groups
}

const laneAt = (x: number, index: number) => x - Math.sign(x) * (12 + (index % 4) * 7)

/** Each of them starts next to its first row. Gives back where the column ends. */
function placeExits(drawing: Drawing, plan: StagePlan, rowAt: (step: string) => number, x: number, sizeOf: SizeOf) {
  const heights = plan.exits.map(({ id }) => sizeOf(id).height)
  const places = stack(plan.exits.map(({ rows }, at) => ({ wanted: rowAt(rows[0]!.row), height: heights[at]! })), -Infinity, ITEM_GAP)
  plan.exits.forEach(({ id, rows }, at) => {
    const y = places[at]!
    drawing.parts.push({ id, x, y, width: SIDE, height: heights[at]! })
    for (const { row, step } of rows) {
      const from = { x: sizeOf(CALL).width / 2, y: rowAt(row) + FIRST_LINE }
      const to = { x, y: y + FIRST_LINE }
      drawing.lines.push({
        id: `${id}<${row}`,
        kind: 'exit',
        path: elbow(from, to, laneAt(x, at)),
        ends: [{ shape: 'dot', angle: 0, ...from }, { shape: 'arrow', angle: 0, ...to }],
        of: [step],
      })
    }
  })
  return places.length ? places.at(-1)! + heights.at(-1)! : 0
}

function placeBeside(drawing: Drawing, plan: StagePlan, rowAt: (step: string) => number, right: number, sizeOf: SizeOf) {
  const blocks = plan.beside.map(({ id, heard }) => {
    const own = sizeOf(id).height
    const heights = heard.map((one) => sizeOf(one.id).height)
    return { own, heights, height: heights.reduce((sum, height) => sum + HEARD_GAP + height, own) }
  })
  const places = stack(plan.beside.map(({ steps }, at) => ({ wanted: rowAt(steps[0]!), height: blocks[at]!.height })), -Infinity, ITEM_GAP)
  const x = right - SIDE
  plan.beside.forEach(({ id, targets, steps, heard }, at) => {
    const y = places[at]!
    drawing.parts.push({ id, x, y, width: SIDE, height: blocks[at]!.own })
    for (const step of steps) {
      const from = { x: -sizeOf(CALL).width / 2, y: rowAt(step) + FIRST_LINE }
      const to = { x: right, y: y + FIRST_LINE }
      drawing.lines.push({
        id: `${id}<${step}`,
        kind: 'link',
        path: elbow(from, to, laneAt(right, at)),
        ends: [{ shape: 'dot', angle: 180, ...from }],
        of: [step, ...targets],
      })
    }
    let top = y + blocks[at]!.own + HEARD_GAP
    heard.forEach((one, index) => {
      const height = blocks[at]!.heights[index]!
      const to = { x, y: top + FIRST_LINE }
      drawing.parts.push({ id: one.id, x, y: top, width: SIDE, height })
      drawing.lines.push({
        id: `${id}>${one.id}`,
        kind: 'signal',
        path: around({ x, y: y + FIRST_LINE }, to, x - HEARD_LANE),
        ends: [{ shape: 'arrow', angle: 0, ...to }],
        of: [...targets, one.action],
      })
      top += height + HEARD_GAP
    })
  })
  return places.length ? places.at(-1)! + blocks.at(-1)!.height : 0
}
