import { expect, test } from 'vitest'
import { shop } from '../fixtures/shop.ts'
import { modelOf } from './model.ts'
import { search } from './search.ts'

const model = modelOf(shop)
const found = (text: string, onlyExposed = false) => search(model, text, onlyExposed).map(({ action }) => action.id)

test('actions are found by name, resource, description and address', () => {
  expect(found('rest')).toEqual(['shop::Product.restock'])
  expect(found('order pl')).toEqual(['shop::Order.place'])
  expect(found('left behind')).toEqual(['shop::Order.place'])
  expect(found('placeOrder')).toEqual(['shop::Order.place'])
  expect(found('/api/shipments')).toEqual(['shop::Shipment.read'])
  expect(found('nonsense')).toEqual([])
})

test('actions are found by what people call them, in any language', () => {
  expect(found('주문하기')).toEqual(['shop::Order.place'])
  expect(found('送出')).toEqual(['shop::Order.place'])
  expect(found('PLACE AN')).toEqual(['shop::Order.place'])
})

test('names come before everything else', () => {
  expect(found('ship')[0]).toBe('shop::Order.ship')
})

test('what clients can not call can be left out', () => {
  expect(found('charge')).toEqual(['shop::Payment.charge'])
  expect(found('charge', true)).toEqual([])
})
