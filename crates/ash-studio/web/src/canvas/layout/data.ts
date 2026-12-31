import dagre from '@dagrejs/dagre'
import type { Relationship, Resource } from '../../blueprint.ts'
import { bandsOf, curve, noDrawing, pair, route, type Box, type Drawing, type End, type Point, type SizeOf } from './drawing.ts'

/** One edge for one connection, also when both resources have a relationship for it. */
export interface Relation {
  id: string
  /** The side with one record comes first when there is one. */
  from: string
  to: string
  fromMany: boolean
  toMany: boolean
  /** The relationships it stands for, as `customer` or `customer, orders`. */
  names: string[]
}

export const cardId = (resource: string) => `resource:${resource}`

const turned = (on: string | null) => on?.split(' = ').reverse().join(' = ')
const isMany = ({ type }: Relationship) => type === 'has_many' || type === 'many_to_many'

export function relationsOf(resources: Resource[]): Relation[] {
  const known = new Set(resources.map(({ id }) => id))
  const all = resources.flatMap(({ id: owner, relationships }) =>
    relationships.filter(({ destination }) => known.has(destination)).map((relationship) => ({ owner, relationship })),
  )
  const done = new Set<Relationship>()
  return all.flatMap(({ owner, relationship }) => {
    if (done.has(relationship)) return []
    done.add(relationship)
    const back = all.filter(
      (other) => other.owner === relationship.destination && other.relationship.destination === owner && !done.has(other.relationship),
    )
    const same = back.find((other) => relationship.on !== null && other.relationship.on === turned(relationship.on))
    const inverse = same ?? (back.length === 1 && (relationship.on === null || back[0]!.relationship.on === null) ? back[0] : undefined)
    if (inverse) done.add(inverse.relationship)

    const toMany = isMany(relationship)
    // Without the other side, whoever belongs to something is one of many.
    const fromMany = inverse ? isMany(inverse.relationship) : relationship.type === 'belongs_to' || relationship.type === 'many_to_many'
    const names = [relationship.name, ...(inverse ? [inverse.relationship.name] : [])]
    const id = `${owner}.${relationship.name}`
    const turn = relationship.type === 'belongs_to'
    return turn
      ? [{ id, from: relationship.destination, to: owner, fromMany: toMany, toMany: fromMany, names: names.reverse() }]
      : [{ id, from: owner, to: relationship.destination, fromMany, toMany, names }]
  })
}

/** From left to right along the relations. Resources without any are in rows below. */
export function layoutData(resources: Resource[], relations: Relation[], sizeOf: SizeOf): Drawing {
  const drawing = noDrawing()
  const linked = new Set(relations.flatMap(({ from, to }) => [from, to]))
  const graph = new dagre.graphlib.Graph({ multigraph: true })
  graph.setGraph({ rankdir: 'LR', nodesep: 40, ranksep: 56, edgesep: 24 })
  for (const { id } of resources) {
    const { width, height } = sizeOf(cardId(id))
    if (linked.has(id)) graph.setNode(id, { width, height })
  }
  for (const { id, from, to } of relations) {
    const { width, height } = sizeOf(id)
    graph.setEdge(from, to, { width: width + 24, height, labelpos: 'c' }, id)
  }
  dagre.layout(graph)

  const boxes = new Map<string, Box>()
  for (const { id } of resources) {
    if (!linked.has(id)) continue
    const { x, y, width, height } = graph.node(id) as { x: number; y: number; width: number; height: number }
    boxes.set(id, { x: x - width / 2, y: y - height / 2, width, height })
  }
  placeOthers(resources.filter(({ id }) => !linked.has(id)).map(({ id }) => id), boxes, sizeOf)
  for (const [id, box] of boxes) drawing.parts.push({ id: cardId(id), ...box })

  const routes = relations.map((relation) => {
    const edge = graph.edge(relation.from, relation.to, relation.id) as { points: Point[]; x: number; y: number }
    return { relation, edge, forward: boxes.get(relation.from)!.x < boxes.get(relation.to)!.x }
  })
  const ports = portsOf(routes, boxes)
  const bands = bandsOf([...linked].map((id) => boxes.get(id)!), 'x')
  for (const { relation, edge, forward } of routes) {
    const { id, from, to, fromMany, toMany } = relation
    const { width, height } = sizeOf(id)
    const end = (many: boolean, point: Point, right: boolean): End => ({ shape: many ? 'many' : 'one', angle: right ? 180 : 0, ...point })
    if (from === to) {
      const { x, y, width: wide } = boxes.get(from)!
      const [first, second] = [{ x: x + wide, y: y + 20 }, { x: x + wide, y: y + 52 }]
      const path = `M ${pair(first.x, first.y)} C ${pair(first.x + 48, first.y)} ${pair(second.x + 48, second.y)} ${pair(second.x, second.y)}`
      drawing.lines.push({ id, kind: 'relation', path, ends: [end(fromMany, first, true), end(toMany, second, true)], of: [from] })
      drawing.parts.push({ id, x: x + wide + 40, y: y + 36 - height / 2, width, height })
      continue
    }
    const [start, stop] = [ports.get(`${id}:from`)!, ports.get(`${id}:to`)!]
    const points = route(start, edge.points.slice(1, -1), stop, bands, 'x')
    const middle = middleOf(points)
    drawing.lines.push({
      id,
      kind: 'relation',
      path: curve(points, 'x'),
      ends: [end(fromMany, start, forward), end(toMany, stop, !forward)],
      of: [from, to],
    })
    drawing.parts.push({ id, x: middle.x - width / 2, y: middle.y - height / 2, width, height })
  }
  return drawing
}

/** The middle of the longest part of a line. */
function middleOf(points: Point[]): Point {
  const parts = points.slice(1).map((to, at) => ({ from: points[at]!, to }))
  const { from, to } = parts.reduce((a, b) => (Math.abs(b.to.x - b.from.x) > Math.abs(a.to.x - a.from.x) ? b : a))
  return { x: (from.x + to.x) / 2, y: (from.y + to.y) / 2 }
}

/** The ends at one side of a card are spread around its middle, in the order of where they go. */
function portsOf(routes: { relation: Relation; edge: { points: Point[] }; forward: boolean }[], boxes: Map<string, Box>) {
  const ends = routes
    .filter(({ relation }) => relation.from !== relation.to)
    .flatMap(({ relation: { id, from, to }, edge: { points }, forward }) => [
      { key: `${id}:from`, card: from, right: forward, towards: points[1]!.y },
      { key: `${id}:to`, card: to, right: !forward, towards: points.at(-2)!.y },
    ])
  const ports = new Map<string, Point>()
  for (const side of Map.groupBy(ends, ({ card, right }) => `${card}:${right}`).values()) {
    const { x, y, width, height } = boxes.get(side[0]!.card)!
    const gap = Math.min(28, height / (side.length + 1))
    side.sort((a, b) => a.towards - b.towards)
    side.forEach(({ key, right }, at) => {
      ports.set(key, { x: right ? x + width : x, y: y + height / 2 + (at - (side.length - 1) / 2) * gap })
    })
  }
  return ports
}

function placeOthers(ids: string[], boxes: Map<string, Box>, sizeOf: SizeOf) {
  const GAP = 40
  const right = Math.max(1200, ...[...boxes.values()].map((box) => box.x + box.width))
  let y = boxes.size > 0 ? Math.max(...[...boxes.values()].map((box) => box.y + box.height)) + 2 * GAP : 0
  let x = 0
  let tallest = 0
  for (const id of ids) {
    const { width, height } = sizeOf(cardId(id))
    if (x > 0 && x + width > right) {
      x = 0
      y += tallest + GAP
      tallest = 0
    }
    boxes.set(id, { x, y, width, height })
    x += width + GAP
    tallest = Math.max(tallest, height)
  }
}
