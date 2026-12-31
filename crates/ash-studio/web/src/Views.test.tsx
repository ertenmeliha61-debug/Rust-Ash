import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { createRef } from 'react'
import { afterEach, expect, test, vi } from 'vitest'
import type { Action, Problem } from './blueprint.ts'
import { shop } from './fixtures/shop.ts'
import type { Live } from './lib/live.ts'
import { modelOf, type Route } from './lib/model.ts'
import { Sidebar } from './panels/Sidebar.tsx'
import { Views } from './Views.tsx'

afterEach(cleanup)

const live: Live = { blueprint: shop, connection: { state: 'connected' }, changed: new Set(), onSeen: vi.fn() }
const props = { selection: null, onSelect: vi.fn(), onNavigate: vi.fn() }
const show = (route: Route, blueprint = shop) => render(<Views {...props} model={modelOf(blueprint)} route={route} live={live} theme="light" />)
/** The marks, with the button or link that they are in. Those that only measure are hidden. */
const marks = () => screen.getAllByRole('img', { name: /of its logic (is|are) not shown$/ }).map((mark) => [mark.closest('a, button, li')!.textContent, mark.title])

test('the map and the list mark the actions whose logic is not shown completely', () => {
  show({ view: 'map' })
  const [one, two] = ['One place of its logic is not shown', '2 places of its logic are not shown']
  expect(marks()).toEqual([
    [expect.stringMatching(/^placePlace an orderpartly shown/), one],
    [expect.stringMatching(/^shippartly shown/), two],
  ])
  cleanup()

  const others = { searchRef: createRef<HTMLInputElement>(), changed: live.changed, themeChoice: 'light', onTheme: vi.fn(), hasRuns: false } as const
  render(<Sidebar {...props} {...others} model={modelOf(shop)} route={{ view: 'map' }} />)
  expect(marks()).toEqual([['placePlace an orderPOST', one], ['shipPOST', two]])
  fireEvent.change(screen.getByRole('combobox', { name: 'Search actions' }), { target: { value: 'ship' } })
  expect(marks()).toContainEqual([expect.stringMatching(/^shipOrder/), two])
})

test('the canvas marks the steps, also those of a reactor, and says when more is cut off', () => {
  const ship = shop.actions.find(({ name }) => name === 'ship')!
  show({ view: 'action', id: ship.id })
  expect(marks()).toEqual([[expect.stringMatching(/^Call a functionpartly shown/), '2 places of its logic are not shown']])
  cleanup()
  show({ view: 'action', id: 'shop::Order.place' })
  expect(marks()).toEqual([[expect.stringMatching(/^Call a functionpricepartly shown/), 'One place of its logic is not shown']])
  cleanup()

  const [step] = ship.stages[2]!.steps
  const logic = [...Array.from({ length: 60 }, (_, at) => ({ ...step!.logic[0]!, id: `${at}` })), step!.logic[2]!]
  const long: Action = { ...ship, stages: ship.stages.with(2, { ...ship.stages[2]!, steps: [{ ...step!, logic }] }) }
  show({ view: 'action', id: ship.id }, { ...shop, actions: [long] })
  const more = screen.getByRole('button', { name: 'and 3 more, 2 of which could not be followed' })
  fireEvent.click(more)
  expect(props.onSelect).toHaveBeenCalledWith({ kind: 'step', action: ship.id, step: step!.id })
})

test('the data model marks the fields whose function is not shown completely', () => {
  const resources = shop.resources.map((resource) => ({
    ...resource,
    fields: resource.fields.map((field) => (field.name === 'total' ? { ...field, unseen: 2 } : field)),
  }))
  show({ view: 'data' }, { ...shop, resources })
  const mark = screen.getByRole('img', { name: '2 places of its logic are not shown' })
  expect(mark.parentElement!.parentElement!.textContent).toMatch(/^total.*partly shown$/)
})

test('only mistakes are in the list of mistakes', () => {
  show({ view: 'map' })
  expect(shop.problems.map(({ kind }) => kind)).toContain('unseen')
  expect(screen.queryByRole('group')).toBeNull()
  cleanup()

  const mistake: Problem = { kind: 'mistake', resource: 'shop::Order', member: null, message: 'there is no such field', source: null }
  show({ view: 'map' }, { ...shop, problems: [...shop.problems, mistake] })
  const list = screen.getByRole('group')
  expect(within(list).getByText('There is a mistake in the definitions')).toBeTruthy()
  expect(within(list).getAllByRole('listitem').map((item) => item.textContent)).toEqual(['Orderthere is no such field'])
})
