import { describe, expect, it } from 'vitest'
import type { Action, Blueprint, ReactorStep, Step } from '../../blueprint.ts'
import { shop } from '../../fixtures/shop.ts'
import { modelOf, shownLogic } from '../../lib/model.ts'
import { layoutData, relationsOf } from './data.ts'
import type { Box, Drawing, Part, SizeOf } from './drawing.ts'
import { CALL, layoutLogic, planOf, RETURN, SIDE, transactionId } from './logic.ts'
import { callsOf, layoutMap, topicId, topicsOf, treeOf } from './map.ts'
import { layoutReactor, reactorIds } from './reactor.ts'

const SPINE = 440
const model = modelOf(shop)
const place = model.actions.get('shop::Order.place')!
const ship = model.actions.get('shop::Order.ship')!
const checkout = model.reactors.get('shop::Checkout')!

const overlap = (a: Box, b: Box) =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
const inside = (a: Box, b: Box) =>
  a.x >= b.x && a.y >= b.y && a.x + a.width <= b.x + b.width && a.y + a.height <= b.y + b.height
/** Pairs of parts that cover each other. Steps with branches contain others, and do not count. */
function overlapping({ parts }: Drawing, contains: (id: string) => boolean = () => false) {
  const alone = parts.filter(({ id }) => !contains(id))
  return alone.flatMap((a, at) => alone.slice(at + 1).flatMap((b) => (overlap(a, b) ? [`${a.id} and ${b.id}`] : [])))
}
const partOf = ({ parts }: Drawing, id: string): Part => parts.find((part) => part.id === id)!

/** Stages get a row of 40 pixels for each step, and everything at the sides is higher than that. */
const sizeFor = (action: Action): SizeOf => (id) => {
  const stage = action.stages.find((stage) => `stage:${stage.id}` === id)
  if (stage) {
    const rows = new Map(stage.steps.map((step, at) => [step.id, 36 + at * 40]))
    return { width: SPINE, height: 40 + stage.steps.length * 40, rows }
  }
  if (id === CALL || id === RETURN) return { width: SPINE, height: 200, rows: new Map() }
  if (/^(exit|beside|heard)/.test(id)) return { width: SIDE, height: 110, rows: new Map() }
  if (id.startsWith('transaction') || id.includes('/branch/')) return { width: 200, height: 18, rows: new Map() }
  return { width: 208, height: 64, rows: new Map() }
}
const drawingOf = (action: Action, of = model) => layoutLogic(planOf(action, of), sizeFor(action))
const isContainer = (id: string) => id.endsWith('/step/shop::Checkout/notes')

describe('the logic of an action', () => {
  it.each(shop.actions)('has a place for everything in $id', (action) => {
    const drawing = drawingOf(action)
    expect(overlapping(drawing, isContainer)).toEqual([])
    const stages = drawing.parts.filter(({ id }) => id.startsWith('stage:'))
    expect(stages.map(({ id }) => id)).toEqual(action.stages.map(({ id }) => `stage:${id}`))
    expect(stages.map(({ y }) => y)).toEqual(stages.map(({ y }) => y).sort((a, b) => a - b))
  })

  it('joins failures with the same status and code in one exit for each stage', () => {
    const [input, rules] = planOf(place, model)
    expect(input!.exits).toMatchObject([{ status: 422, code: 'invalid', messages: ['is required', 'must be at least 1'] }])
    expect(input!.exits[0]!.steps).toEqual(place.stages[0]!.steps.map(({ id }) => id))
    expect(rules!.exits).toHaveLength(1)
  })

  it('puts a frame around the stages of a transaction only', () => {
    const drawing = drawingOf(ship)
    const frame = drawing.frames.find(({ kind }) => kind === 'transaction')!
    expect(frame.id).toBe(transactionId(ship.stages[2]!))
    for (const stage of ship.stages) {
      expect(inside(partOf(drawing, `stage:${stage.id}`), frame)).toBe(stage.in_transaction)
    }
  })

  it('has room for a reactor in a transaction, between exits and what else takes part', () => {
    const [write, emit] = [ship.stages[3]!, ship.stages[4]!]
    const both: Step = { ...emit.steps[0]!, id: 'both', failure: write.steps[0]!.failure, links: [...emit.steps[0]!.links, { kind: 'reactor', id: checkout.id, label: 'runs' }] }
    const action: Action = { ...ship, stages: [...ship.stages.slice(0, 4), { ...emit, steps: [both] }, ...ship.stages.slice(5)] }
    const drawing = drawingOf(action)
    expect(overlapping(drawing, isContainer)).toEqual([])
    const [transaction, reactor] = ['transaction', 'reactor'].map((kind) => drawing.frames.find((frame) => frame.kind === kind)!)
    expect(inside(reactor!, transaction!)).toBe(true)
    for (const part of drawing.parts) {
      if (/^(exit|beside|heard)/.test(part.id)) expect(overlap(part, reactor!)).toBe(false)
    }
  })

  it('leads from the line of a function that refuses the call to the way out', () => {
    const [plan] = planOf(ship, model).slice(2)
    const step = ship.stages[2]!.steps[0]!
    const line = `${step.id}/1.0/0`
    expect(plan!.exits).toMatchObject([{ status: 422, messages: ['has to wait for the others'], steps: [step.id], rows: [{ row: line, step: step.id }] }])
    // What is too long for the card is only in the inspector, and the way out begins at the step.
    const long = { ...step, logic: [...Array.from({ length: 60 }, (_, at) => ({ ...step.logic[0]!, id: `${at}` })), step.logic[1]!] }
    const action = { ...ship, stages: ship.stages.with(2, { ...ship.stages[2]!, steps: [long] }) }
    expect(planOf(action, model)[2]!.exits[0]!.rows).toEqual([{ row: step.id, step: step.id }])
    expect(shownLogic(long)).toMatchObject({ nodes: { length: 60 }, hidden: 2, unseen: 0 })
    // What could not be followed is counted, also deep inside of what is cut off.
    expect(shownLogic({ logic: [...long.logic, step.logic[2]!] })).toMatchObject({ hidden: 5, unseen: 2 })
  })

  it('shows signals with the actions that hear them, once for each stage', () => {
    const [signal] = planOf(ship, model)[4]!.beside
    expect(signal).toMatchObject({ kind: 'signal', labels: ['emits'], heard: [{ action: 'shop::Shipment.prepare' }] })
  })
})

describe('a reactor', () => {
  const size: SizeOf = () => ({ width: 208, height: 64, rows: new Map() })
  it('has every step below those that it waits for', () => {
    const graph = layoutReactor('at', checkout, size)
    for (const step of checkout.steps) {
      const own = partOf(graph, reactorIds.step('at', step.id))
      expect(inside(own, { x: 0, y: 0, width: graph.width, height: graph.height })).toBe(true)
      for (const before of step.after) {
        const other = partOf(graph, reactorIds.step('at', before))
        expect(own.y).toBeGreaterThanOrEqual(other.y + other.height)
      }
    }
  })

  it('contains steps in branches in branches', () => {
    const leaf = (id: string): ReactorStep => ({ ...checkout.steps[0]!, id, arguments: [], after: [] })
    const outer = (id: string, steps: ReactorStep[]): ReactorStep => ({ ...leaf(id), branches: [{ label: 'yes', steps }, { label: 'no', steps: [] }] })
    const graph = layoutReactor('at', { ...checkout, inputs: [], steps: [outer('a', [outer('b', [leaf('c'), leaf('d')])]), leaf('e')] }, size)
    const [a, b, c, d, e] = ['a', 'b', 'c', 'd', 'e'].map((id) => partOf(graph, reactorIds.step('at', id)))
    expect(inside(b!, a!) && inside(c!, b!) && inside(d!, b!)).toBe(true)
    expect(overlap(c!, d!) || overlap(a!, e!)).toBe(false)
  })
})

describe('the map', () => {
  /** Many actions, some without a domain. */
  const large: Blueprint = {
    ...shop,
    resources: [...shop.resources, ...Array.from({ length: 12 }, (_, at) => ({ ...shop.resources[0]!, id: `r${at}`, domain: null }))],
    actions: [...shop.actions, ...Array.from({ length: 60 }, (_, at) => ({ ...place, id: `a${at}`, resource: `r${at % 11}` }))],
  }
  const size: SizeOf = (id) => ({ width: 100 + (id.length % 7) * 20, height: id.startsWith('action') ? 28 : 40, rows: new Map() })

  it('shows everything, and each topic in the middle of what is inside', () => {
    const of = modelOf(large)
    const tree = treeOf(of)
    const drawing = layoutMap(tree, callsOf(of), new Set(), size)
    expect(overlapping(drawing)).toEqual([])
    for (const { id } of large.actions) expect(partOf(drawing, topicId('action', id))).toBeDefined()
    for (const topic of topicsOf(tree)) {
      if (topic.inside.length === 0) continue
      const middles = [topic, topic.inside[0]!, topic.inside.at(-1)!].map(({ id }) => partOf(drawing, id)).map(({ y, height }) => y + height / 2)
      expect(middles[0]).toBeCloseTo((middles[1]! + middles[2]!) / 2)
    }
  })

  it('leaves out what is collapsed, and joins calls with what is still there', () => {
    const calls = callsOf(model)
    expect(calls.map(({ from, to }) => [from, to])).toEqual([
      ['shop::Order.ship', 'shop::Shipment.prepare'],
      ['shop::Order.place', 'shop::Payment.charge'],
    ])
    const drawing = layoutMap(treeOf(model), calls, new Set([topicId('domain', 'shop::Sales')]), size)
    expect(drawing.parts.some(({ id }) => id === topicId('resource', 'shop::Order'))).toBe(false)
    // To the name of the signal, and from there to the one that hears it.
    expect(drawing.lines.filter(({ kind }) => kind === 'signal').map(({ of }) => of.length)).toEqual([2, 3])
    expect(drawing.lines.filter(({ kind }) => kind === 'call')).toHaveLength(0)
  })
})

describe('the data', () => {
  it('has one edge for relationships that belong together', () => {
    const relations = relationsOf(shop.resources)
    expect(relations.map(({ from, to, names, fromMany, toMany }) => [from, fromMany, to, toMany, names.join()])).toEqual([
      ['shop::Customer', false, 'shop::Order', true, 'orders,customer'],
      ['shop::Product', false, 'shop::Order', true, 'product'],
      ['shop::Order', false, 'shop::Payment', false, 'payment,order'],
      ['shop::Order', false, 'shop::Shipment', true, 'order'],
    ])
  })

  it('has a place for resources with, without and only with their own relations', () => {
    const own = { ...shop.resources[2]!.relationships[0]!, name: 'parent', destination: 'tree', on: null }
    const resources = [...shop.resources, { ...shop.resources[0]!, id: 'alone' }, { ...shop.resources[0]!, id: 'tree', relationships: [own] }]
    const relations = relationsOf(resources)
    const size: SizeOf = (id) => (id.startsWith('resource') ? { width: 268, height: 200, rows: new Map() } : { width: 90, height: 20, rows: new Map() })
    const drawing = layoutData(resources, relations, size)
    expect(overlapping(drawing)).toEqual([])
    expect(drawing.parts).toHaveLength(resources.length + relations.length)
  })
})
