import { useMemo, type CSSProperties, type ReactNode } from 'react'
import type { Action } from '../blueprint.ts'
import { stepsIn, type Model, type ViewProps } from '../lib/model.ts'
import { CallCard } from './CallCard.tsx'
import { Canvas, fitted, type Room } from './Canvas.tsx'
import type { Box } from './layout/drawing.ts'
import { CALL, layoutLogic, planOf, RETURN, transactionId, type StagePlan } from './layout/logic.ts'
import { reactorIds } from './layout/reactor.ts'
import { BranchLabel, InputPill, ReactorHead, ReactorStepCard } from './ReactorCards.tsx'
import { ReturnCard } from './ReturnCard.tsx'
import { BesideCard, ExitCard, HeardCard } from './SideCards.tsx'
import { StageCard, TransactionLabel } from './StageCard.tsx'
import { useSizes } from './useSizes.tsx'
import { ViewContext } from './view.ts'

/** What functions do needs more room than the names of steps. */
const WIDE = { '--spine': '560px' } as CSSProperties
const hasLogic = (action: Action) => action.stages.some((stage) => stage.steps.some((step) => step.logic.length > 0))

/** How one action runs: from top to bottom, with its ways out to the right and what else takes part to the left. */
export function LogicView({ action, ...view }: ViewProps & { action: Action }) {
  const { model } = view
  const plans = useMemo(() => planOf(action, model), [action, model])
  const elements = useMemo(() => elementsOf(action, plans, model), [action, plans, model])
  const { sizeOf, ruler } = useSizes(elements)
  const drawing = useMemo(() => layoutLogic(plans, sizeOf), [plans, sizeOf])
  return (
    <ViewContext value={view}>
      {ruler}
      <Canvas key={action.id} drawing={drawing} elements={elements} start={start} />
    </ViewContext>
  )
}

function elementsOf(action: Action, plans: StagePlan[], model: Model): Map<string, ReactNode> {
  // All cards from top to bottom are equally wide.
  const inSpine = (card: ReactNode) => <div style={hasLogic(action) ? WIDE : undefined}>{card}</div>
  const elements = new Map<string, ReactNode>([
    [CALL, inSpine(<CallCard action={action} model={model} />)],
    [RETURN, inSpine(<ReturnCard action={action} />)],
  ])
  for (const { id, stage, exits, beside, reactors } of plans) {
    elements.set(id, inSpine(<StageCard action={action.id} stage={stage} />))
    if (stage.in_transaction) elements.set(transactionId(stage), <TransactionLabel />)
    for (const exit of exits) elements.set(exit.id, <ExitCard action={action.id} exit={exit} />)
    for (const other of beside) {
      elements.set(other.id, <BesideCard beside={other} />)
      for (const heard of other.heard) elements.set(heard.id, <HeardCard {...heard} />)
    }
    for (const { id: at, reactor } of reactors) {
      elements.set(reactorIds.head(at), <ReactorHead reactor={reactor} />)
      for (const input of reactor.inputs) elements.set(reactorIds.input(at, input.name), <InputPill {...input} />)
      for (const step of stepsIn(reactor.steps)) {
        elements.set(reactorIds.step(at, step.id), <ReactorStepCard reactor={reactor} step={step} />)
        step.branches.forEach((branch, index) => elements.set(reactorIds.branch(at, step.id, index), <BranchLabel {...branch} />))
      }
    }
  }
  return elements
}

/** In the middle when it fits. Otherwise from the top, with the spine as near to the middle as the sides allow. */
function start(bounds: Box, room: Room) {
  const all = fitted(bounds, room, 1)
  if (all) return all
  const MARGIN = 24
  const middle = room.width / 2
  const left = middle + bounds.x - MARGIN
  const right = room.width - MARGIN - (middle + bounds.x + bounds.width)
  const shift = left > 0 && right < 0 ? -Math.min(left, -right) : right > 0 && left < 0 ? Math.min(right, -left) : 0
  return { zoom: 1, x: middle + shift, y: 32 - bounds.y }
}
