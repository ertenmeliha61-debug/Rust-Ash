import type {
  Action,
  Blueprint,
  Domain,
  Entry,
  LogicNode,
  Reactor,
  ReactorStep,
  Resource,
  Signal,
  Stage,
  Step,
} from '../blueprint.ts'

/** A blueprint in which everything can be found by its id. */
export interface Model {
  blueprint: Blueprint
  domains: Map<string, Domain>
  resources: Map<string, Resource>
  actions: Map<string, Action>
  reactors: Map<string, Reactor>
  signals: Map<string, Signal>
  /** The actions of each resource, in the order of the document. */
  actionsOf: Map<string, Action[]>
}

const byId = <T extends { id: string }>(items: T[]) => new Map(items.map((item) => [item.id, item]))

export function modelOf(blueprint: Blueprint): Model {
  return {
    blueprint,
    domains: byId(blueprint.domains),
    resources: byId(blueprint.resources),
    actions: byId(blueprint.actions),
    reactors: byId(blueprint.reactors),
    signals: byId(blueprint.signals),
    actionsOf: Map.groupBy(blueprint.actions, (action) => action.resource),
  }
}

/** Whether clients can call an action, and not only the code of the backend. */
export const isExposed = (action: Action) => action.entries.some(({ protocol }) => protocol !== 'rust' && protocol !== 'admin')

/** Whether it only runs when other code of the backend calls it. */
export const isInternal = (action: Action) => action.entries.every(({ protocol }) => protocol === 'rust') && action.triggers.length === 0

/** `Order.place` */
export const nameOf = (action: Action, model: Model) => `${model.resources.get(action.resource)?.name ?? action.resource}.${action.name}`

/** Whether it is in the admin pages, which are for staff and no clients. */
export const isInAdmin = (action: Action) => action.entries.some(({ protocol }) => protocol === 'admin')

/** The entry that stands for an action where there is only room for one. */
export const mainEntry = (action: Action): Entry | undefined =>
  action.entries.find((entry) => entry.protocol === 'rest') ?? action.entries.find((entry) => entry.protocol === 'files') ?? action.entries.find((entry) => entry.protocol !== 'admin')

/** What the page shows. Without a tab, it is the logic of the action. It is in the hash of the URL, so that it survives a reload and can be shared. */
export type Route = { view: 'map' } | { view: 'data' } | { view: 'runs' } | { view: 'action'; id: string; tab?: 'fields' }

/** What the inspector shows. Every part of a canvas that can be clicked selects one of these. */
export type Selection =
  | { kind: 'action'; id: string }
  | { kind: 'resource'; id: string }
  | { kind: 'signal'; id: string }
  | { kind: 'step'; action: string; step: string }
  | { kind: 'reactor-step'; reactor: string; step: string }

export const isSame = (a: Selection | null, b: Selection | null) => JSON.stringify(a) === JSON.stringify(b)

export function findStep(action: Action, id: string): { stage: Stage; step: Step } | undefined {
  for (const stage of action.stages) {
    const step = stage.steps.find((step) => step.id === id)
    if (step) return { stage, step }
  }
  return undefined
}

export function findReactorStep(steps: ReactorStep[], id: string): ReactorStep | undefined {
  for (const step of steps) {
    if (step.id === id) return step
    const inside = findReactorStep(step.branches.flatMap((branch) => branch.steps), id)
    if (inside) return inside
  }
  return undefined
}

/** Everything that functions do, also inside of something else. */
export const nodesIn = (nodes: LogicNode[]): LogicNode[] =>
  nodes.flatMap((node) => [node, ...nodesIn(node.branches.flatMap((branch) => branch.nodes))])

/** In how many places of a logic nobody could follow what happens. */
export const unseenIn = (logic: LogicNode[]): number => nodesIn(logic).filter(({ kind }) => kind === 'unseen').length

/** The steps of a reactor, and all steps inside of them. */
export const stepsIn = (steps: ReactorStep[]): ReactorStep[] =>
  steps.flatMap((step) => [step, ...stepsIn(step.branches.flatMap((branch) => branch.steps))])

/** The same as `unseenIn` for a step of a reactor. Of another reactor that it runs, the canvas only has the name, so its places count here. */
export function unseenBy(step: ReactorStep, model: Model, outer: string[] = []): number {
  const ran = step.links.filter(({ kind, id }) => kind === 'reactor' && !outer.includes(id))
  const inside = ran.flatMap(({ id }) => stepsIn(model.reactors.get(id)?.steps ?? []).map((inner) => unseenBy(inner, model, [...outer, id])))
  return inside.reduce((sum, count) => sum + count, unseenIn(step.logic))
}

/** The ids of the actions that an action runs later, by an extension or in its own functions. */
export const laterOf = (action: Action): string[] => {
  const steps = action.stages.flatMap((stage) => stage.steps)
  const jobs = [...steps, ...nodesIn(steps.flatMap((step) => step.logic))].filter(({ kind }) => kind === 'job')
  return [...new Set(jobs.flatMap(({ links }) => links.filter(({ kind }) => kind === 'action').map(({ id }) => id)))]
}

/** The actions that run another one later. */
export const askingFor = (action: Action, { blueprint }: Model): Action[] => blueprint.actions.filter((other) => laterOf(other).includes(action.id))

/** More than this does not fit into a card. The inspector has all of it. */
const MOST_NODES = 60
/** What a card shows of the functions of a step, how much it leaves out, and how much of that is `unseen`. */
export function shownLogic({ logic }: { logic: LogicNode[] }): { nodes: LogicNode[]; hidden: number; unseen: number } {
  let count = 0
  const nodes = logic.filter((node) => (count += nodesIn([node]).length) <= MOST_NODES || node === logic[0])
  return { nodes, hidden: nodesIn(logic).length - nodesIn(nodes).length, unseen: unseenIn(logic) - unseenIn(nodes) }
}

/** What every view on the canvas gets. */
export interface ViewProps {
  model: Model
  selection: Selection | null
  /** `null` selects nothing. */
  onSelect: (selection: Selection | null) => void
  onNavigate: (route: Route) => void
  /** The ids of actions and resources that are new or different since the last version of the backend. */
  changed: ReadonlySet<string>
  theme: 'light' | 'dark'
}
