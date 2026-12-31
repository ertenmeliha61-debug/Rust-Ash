import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { Blueprint } from '../blueprint.ts'
import { shop } from '../fixtures/shop.ts'
import { blueprintUrl, changesBetween, useLive } from './live.ts'
import { folderOf } from './page.tsx'

/** The shop after somebody has worked on it. */
function edited(revision: string, edit: (blueprint: Blueprint) => void): Blueprint {
  const next = structuredClone(shop)
  next.app.revision = revision
  edit(next)
  return next
}
const answer = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status })
const later = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms))

const fetched = vi.fn<typeof fetch>()
beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('fetch', fetched)
})
afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  fetched.mockReset()
})

test('the document is next to the page', () => {
  expect(blueprintUrl(folderOf('/'))).toBe('/blueprint.json')
  expect(blueprintUrl(folderOf('/studio'))).toBe('/studio/blueprint.json')
  expect(blueprintUrl(folderOf('/studio/'))).toBe('/studio/blueprint.json')
  expect(blueprintUrl(folderOf('/studio/index.html'))).toBe('/studio/blueprint.json')
})

test('an action is changed by what it does, not by where it is', () => {
  const next = edited('2', ({ actions, resources }) => {
    for (const { source } of [...actions, ...resources]) if (source) source.line += 7
    actions.find(({ name }) => name === 'restock')!.stages[1]!.steps[0]!.source!.line += 7
    actions.find(({ name }) => name === 'ship')!.stages[0]!.steps[0]!.title = 'status must be :packed'
    actions.push({ ...actions[0]!, id: 'shop::Product.count', name: 'count' })
  })
  expect(changesBetween(shop, next)).toEqual(['shop::Order.ship', 'shop::Product.count'])
})

test('it follows the backend, also after it was away', async () => {
  fetched.mockImplementation(async () => answer(shop))
  const { result } = renderHook(() => useLive('/blueprint.json'))
  expect(result.current.connection.state).toBe('loading')
  await later(0)
  expect(result.current.connection.state).toBe('connected')
  expect(result.current.changed.size).toBe(0)

  fetched.mockRejectedValue(new TypeError('Failed to fetch'))
  await later(2000)
  expect(result.current.connection.state).toBe('waiting')
  expect(result.current.blueprint?.app.name).toBe('Shop')

  const next = edited('2', ({ actions }) => {
    actions.find(({ name }) => name === 'place')!.description = 'Buys a product.'
  })
  fetched.mockImplementation(async () => answer(next))
  await later(2000)
  expect(result.current.connection.state).toBe('connected')
  expect([...result.current.changed]).toEqual(['shop::Order.place'])

  act(() => result.current.onSeen('shop::Order.place'))
  expect(result.current.changed.size).toBe(0)
})

test('an answer that is no blueprint is an error, and says what to do', async () => {
  fetched.mockImplementation(async () => new Response('<!doctype html>'))
  const { result } = renderHook(() => useLive('/studio/blueprint.json'))
  await later(0)
  expect(result.current.connection).toEqual({ state: 'failed', problem: 'no_blueprint', url: '/studio/blueprint.json' })

  fetched.mockImplementation(async () => answer({ ...shop, format: 2 }))
  await later(2000)
  expect(result.current.connection).toMatchObject({ state: 'failed', problem: 'other_version' })
})
