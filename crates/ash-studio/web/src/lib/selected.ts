import type { Action, Reactor, ReactorStep, Resource, Signal, Stage, Step } from '../blueprint.ts'
import { findReactorStep, findStep, type Model, type Selection } from './model.ts'

/** A selection, with what it stands for. */
export type Selected =
  | { kind: 'action'; action: Action }
  | { kind: 'resource'; resource: Resource }
  | { kind: 'signal'; signal: Signal }
  | { kind: 'step'; action: Action; stage: Stage; step: Step }
  | { kind: 'reactor-step'; reactor: Reactor; step: ReactorStep }

/** `null` when it does not exist (any more). */
export function selectedIn(model: Model, selection: Selection): Selected | null {
  switch (selection.kind) {
    case 'action': {
      const action = model.actions.get(selection.id)
      return action ? { kind: 'action', action } : null
    }
    case 'resource': {
      const resource = model.resources.get(selection.id)
      return resource ? { kind: 'resource', resource } : null
    }
    case 'signal': {
      const signal = model.signals.get(selection.id)
      return signal ? { kind: 'signal', signal } : null
    }
    case 'step': {
      const action = model.actions.get(selection.action)
      const found = action && findStep(action, selection.step)
      return found ? { kind: 'step', action, ...found } : null
    }
    case 'reactor-step': {
      const reactor = model.reactors.get(selection.reactor)
      const step = reactor && findReactorStep(reactor.steps, selection.step)
      return step ? { kind: 'reactor-step', reactor, step } : null
    }
  }
}
