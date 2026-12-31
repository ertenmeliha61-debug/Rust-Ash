import { expect, test } from 'vitest'
import type { Text } from '../blueprint.ts'
import { shop } from '../fixtures/shop.ts'
import { examplesOf } from './calls.ts'
import { modelOf } from './model.ts'

const model = modelOf(shop)
const examples = (id: string) => examplesOf(model.actions.get(id)!, model).map(({ code }) => code)
const listOf = (type: Text): Text => ({ phrase: 'list_of', text: '', values: { type } })
const atLeast = (value: Text): Text => ({ phrase: 'at_least', text: '', values: { value } })
const characters = (number: number): Text => ({ phrase: 'characters', text: '', values: { number: String(number) } })
const uuid = '7d1f0c52-3c1e-4b8a-9a55-0f2d6c1b7e10'

test('inputs are in the body, or in the query of a read', () => {
  expect(examples('shop::Order.place')).toEqual([
    `curl '${location.origin}/api/orders/actions/place' \\\n  --json '{\n    "product_id": "${uuid}",\n    "quantity": 1\n  }'`,
    `mutation {\n  placeOrder(input: {\n    productId: "${uuid}"\n    quantity: 1\n  }) {\n    id status quantity customerId\n  }\n}`,
  ])
  expect(examples('shop::Product.search')).toEqual([
    `curl '${location.origin}/api/products/actions/search?text=example'`,
    'query {\n  searchProducts(text: "example") {\n    records { id name price stock }\n    more\n  }\n}',
  ])
})

test('an update needs the key of its record', () => {
  const [rest, graphql] = examples('shop::Order.ship')
  expect(rest).toBe(`curl -X POST '${location.origin}/api/orders/${uuid}/actions/ship'`)
  expect(graphql).toContain(`shipOrder(id: "${uuid}") {`)
})

test('values fit the types of the inputs', () => {
  const place = model.actions.get('shop::Order.place')!
  const input = { ...place.inputs[0]!, constraints: [] }
  const inputs = [
    { ...input, name: 'status', type: 'atom', constraints: [{ phrase: 'one_of', text: '', values: { values: { any: ['in_progress', 'done'] } } }] },
    { ...input, name: 'tags', type: listOf('string'), constraints: [{ phrase: 'each', text: '', values: { constraint: atLeast(characters(9)) } }] },
    { ...input, name: 'price', type: 'decimal', constraints: [{ phrase: 'more_than', text: '', values: { value: '0' } }] },
  ]
  const [rest, graphql] = examplesOf({ ...place, inputs }, model).map(({ code }) => code)
  expect(JSON.parse(/--json '([^]*)'$/.exec(rest!)![1]!)).toEqual({ status: 'in_progress', tags: ['example t'], price: '1.00' })
  expect(graphql).toContain('status: IN_PROGRESS\n    tags: ["example t"]\n    price: "1.00"')
})

test('maps have what is required in them', () => {
  const place = model.actions.get('shop::Order.place')!
  const part = { type: 'integer', required: true, constraints: [atLeast('2')], labels: {}, description: null, parts: [] }
  const parts = [{ ...part, name: 'unit_count' }, { ...part, name: 'note', required: false }]
  const inputs = [{ ...place.inputs[0]!, name: 'lines', type: listOf('Line'), constraints: [], parts }]
  const [rest, graphql] = examplesOf({ ...place, inputs }, model).map(({ code }) => code)
  expect(JSON.parse(/--json '([^]*)'$/.exec(rest!)![1]!)).toEqual({ lines: [{ unit_count: 2 }] })
  expect(graphql).toContain('lines: [{unitCount: 2}]')
})

test('files are parts of a form', () => {
  const ship = model.actions.get('shop::Order.ship')!
  const input = { ...model.actions.get('shop::Order.place')!.inputs[0]!, constraints: [], required: true }
  const inputs = [
    { ...input, name: 'photos', type: listOf('file') },
    { ...input, name: 'size', type: 'integer' },
  ]
  const entries = [{ protocol: 'files' as const, method: 'POST', target: '/files/orders/{key}/actions/ship', path: null }]
  const [form] = examplesOf({ ...ship, inputs, entries }, model).map(({ code }) => code)
  expect(form).toBe(`curl '${location.origin}/files/orders/${uuid}/actions/ship' \\\n  -F 'photos=@photo.png' \\\n  -F 'size=1'`)
})
