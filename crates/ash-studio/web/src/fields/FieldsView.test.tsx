import { cleanup, render, screen, within } from '@testing-library/react'
import { afterEach, expect, test } from 'vitest'
import type { Action } from '../blueprint.ts'
import { shop } from '../fixtures/shop.ts'
import { modelOf } from '../lib/model.ts'
import { FieldsView } from './FieldsView.tsx'
import { commentOf } from './lines.ts'

afterEach(cleanup)

const model = modelOf(shop)
const place = model.actions.get('shop::Order.place')!
const show = (action: Action) => render(<FieldsView action={action} model={model} />)
/** The names of the fields in a table, and what is said about each. */
const rowsOf = (table: string) =>
  within(screen.getByRole('table', { name: table }))
    .getAllByRole('row')
    .slice(1)
    .map((row) => [...row.children].map((cell) => cell.textContent))

test('each field has its names in all languages, and what is in it comes right after it', () => {
  show(place)
  expect(rowsOf('Name of the action')).toEqual([['place Generic action', '주문하기', '注文する', 'Place an order', '送出訂單', '提交订单']])
  expect(rowsOf('Fields to send')).toEqual([
    ['product_id uuidrequired', '상품 ID', '商品 ID', 'Product ID', '商品 ID', '商品 ID'],
    ['quantity integerdefault 1 · at least 1', '수량', '数量', 'Quantity', '–', '–'],
  ])
  expect(rowsOf('Fields that come back').map(([field]) => field)).toEqual([
    'Always there',
    'id uuid',
    'address mapcan be null',
    'city string',
    'Only when asked for',
    'total decimalcalculation',
  ])
  expect(document.querySelectorAll('td[lang="zh-TW"]')).toHaveLength(7)
})

test('it says which names are missing, and not when there are none', () => {
  show(place)
  const missing = screen.getByRole('region', { name: 'Without a name in every language' })
  expect(missing.textContent).toContain('quantity, address, address.city, total.')
  cleanup()
  show({ ...place, inputs: place.inputs.slice(0, 1), output: { ...place.output, fields: place.output.fields.slice(0, 1) } })
  expect(screen.queryByRole('region', { name: /Without a name/ })).toBeNull()
  cleanup()
  show({ ...place, labels: { ko: '주문하기' }, inputs: [], output: { ...place.output, fields: [] } })
  expect(screen.getByRole('region', { name: /Without a name/ }).textContent).toContain('place.')
})

test('the key is sent in the address, and an input is not mixed up with a parameter', () => {
  const ship = model.actions.get('shop::Order.ship')!
  show(ship)
  expect(rowsOf('Fields to send')[0]![0]).toBe('id uuidrequired · in the address')
  cleanup()
  const read = model.actions.get('shop::Order.read')!
  show({ ...read, inputs: [{ ...place.inputs[1]!, name: 'limit' }], parameters: ['fields', 'limit'] })
  expect(rowsOf('Fields to send')[0]![0]).toContain('input.limit integer')
  expect(screen.getByText('How many records a page has at most.')).toBeTruthy()
})

test('a field can be copied with its names as a comment', () => {
  const [first, second] = place.inputs
  expect(commentOf(first!)).toBe('product_id // ko: 상품 ID · ja: 商品 ID · en: Product ID · zh-TW: 商品 ID · zh-CN: 商品 ID')
  expect(commentOf(second!)).toBe('quantity // ko: 수량 · ja: 数量 · en: Quantity')
  expect(commentOf({ name: 'total', labels: {} })).toBe('total')
})
