import { cleanup, render, screen, within } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import type { Blueprint } from '../blueprint.ts'
import { report, shop } from '../fixtures/shop.ts'
import { modelOf } from '../lib/model.ts'
import { relative, rowsOf, startsLater, type Report } from '../lib/runs.ts'
import { RunsView } from './RunsView.tsx'

const model = modelOf(shop)
const answer = (report: Report) => vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify(report))))
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

test('each trigger, and what others run later, has a row that leads to its action', async () => {
  answer(report())
  render(<RunsView model={model} />)
  const rows = (await screen.findAllByRole('row')).slice(1)
  expect(rows).toHaveLength(3)
  const [night, unpaid, prepare] = rows.map((row) => within(row))
  expect(night!.getByRole('link').getAttribute('href')).toBe('#/action/shop%3A%3AOrder.cancel_forgotten')
  expect(night!.getByText('Every day at 03:00')).toBeTruthy()
  expect(night!.getByText('Worked')).toBeTruthy()
  // What went wrong is said, and not only shown with a colour.
  expect(unpaid!.getByText('Failed')).toBeTruthy()
  expect(unpaid!.getByText('3 failed')).toBeTruthy()
  expect(unpaid!.getByText(/did not answer/)).toBeTruthy()
  expect(prepare!.getByText('After Order.confirm')).toBeTruthy()
})

test('without a queue the triggers are still there', async () => {
  answer({ queue: 'none', runs: [] })
  render(<RunsView model={model} />)
  expect(await screen.findByText(/No queue is running/)).toBeTruthy()
  expect(screen.getAllByRole('row')).toHaveLength(4)
  cleanup()
  answer({ queue: 'failed', runs: [] })
  render(<RunsView model={model} />)
  expect(await screen.findByText(/can not be read/)).toBeTruthy()
})

test('only what runs by itself or later is about runs', () => {
  expect(startsLater(model)).toBe(true)
  const plain: Blueprint = { ...shop, actions: shop.actions.filter(({ name }) => !['confirm', 'cancel_forgotten'].includes(name)) }
  expect(startsLater(modelOf(plain))).toBe(false)
  expect(rowsOf(modelOf(plain), [])).toEqual([])
  // A webhook has no next time, and waits for nothing.
  expect(rowsOf(model, []).map(({ trigger }) => trigger?.name)).toEqual(['every_night', 'unpaid', undefined])
})

test('times are said like people say them', () => {
  const now = new Date('2026-12-31T12:00:00Z')
  expect(relative('en', '2026-12-31T12:04:30Z', now)).toBe('in 4 minutes')
  expect(relative('ko', '2026-12-30T12:00:00Z', now)).toBe('어제')
  expect(relative('zh-TW', '2026-12-31T09:00:00Z', now)).toBe('3 小時前')
})
