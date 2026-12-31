import { act, renderHook } from '@testing-library/react'
import { expect, test } from 'vitest'
import type { Route } from './model.ts'
import { hashOf, navigate, routeOf, useRoute } from './route.ts'

test('every route survives a reload', () => {
  const routes: Route[] = [{ view: 'map' }, { view: 'data' }, { view: 'runs' }, { view: 'action', id: 'shop::Order.is open?/#1' }, { view: 'action', id: 'shop::Order.ship', tab: 'fields' }]
  for (const route of routes) expect(routeOf(hashOf(route))).toEqual(route)
})

test('what is no route is the map', () => {
  for (const hash of ['', '#', '#/', '#/action/', '#/action/%E0%A4%A', '#/action/a/other', '#/other']) {
    expect(routeOf(hash)).toEqual({ view: 'map' })
  }
})

test('the hook follows the address', () => {
  const { result } = renderHook(useRoute)
  act(() => {
    navigate({ view: 'action', id: 'shop::Order.ship' })
    dispatchEvent(new HashChangeEvent('hashchange'))
  })
  expect(result.current).toEqual({ view: 'action', id: 'shop::Order.ship' })
})
