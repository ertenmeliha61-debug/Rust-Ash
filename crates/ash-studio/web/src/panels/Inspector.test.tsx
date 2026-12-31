import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import type { Action, StageKind } from '../blueprint.ts'
import { shop } from '../fixtures/shop.ts'
import { modelOf, type Selection } from '../lib/model.ts'
import { selectedIn } from '../lib/selected.ts'
import { Inspector } from './Inspector.tsx'

afterEach(cleanup)

const model = modelOf(shop)
const stepOf = (action: Action, kind: StageKind, at = 0) => action.stages.find((stage) => stage.kind === kind)!.steps[at]!.id

function show(selection: Selection) {
  const props = { onClose: vi.fn(), onSelect: vi.fn(), onNavigate: vi.fn() }
  render(<Inspector model={model} selected={selectedIn(model, selection)!} {...props} />)
  return props
}

test('a policy says who may do what, and what others see', () => {
  const read = model.actions.get('shop::Order.read')!
  show({ kind: 'step', action: read.id, step: stepOf(read, 'authorize', 1) })
  const text = screen.getByLabelText('Details').textContent
  expect(text).toContain('Refuse unlessactor is present')
  expect(text).toContain('Allow ifcustomer_id == actor.id')
  expect(text).toContain('are left out')
  expect(text).toContain('403 Not allowed')
  expect(text).toContain('"code": "forbidden"')
  expect(text).not.toContain('bypass')
  expect(screen.queryByText('Options')).toBeNull()
})

test('a step says what its function does', () => {
  const ship = model.actions.get('shop::Order.ship')!
  const { onNavigate } = show({ kind: 'step', action: ship.id, step: stepOf(ship, 'before') })
  const lines = screen.getAllByRole('listitem').map((line) => line.textContent)
  expect(lines).toEqual([
    'Read records ash::count(shipments, all())',
    'If waiting > 100Refuse it has to wait for the others 422otherwiseNothing',
    'Refuse it has to wait for the others 422',
    // Why something is not shown is a sentence below it.
    expect.stringMatching(/^What happens here is not shown warehouse\.tell\(&order, print_label\)No implementation of Warehouse was found in the source code\.given to tell, which/),
    'Read from shipmentsParts of it are only known when it runs',
    'What happens here is not shown sqlx::query(&statement)This SQL is only put together when it runs.',
  ])
  fireEvent.click(screen.getByRole('button', { name: 'Read records' }))
  expect(onNavigate).toHaveBeenCalledWith({ view: 'action', id: 'shop::Shipment.read' })
})

test('a signal leads to who hears it', () => {
  const { onNavigate } = show({ kind: 'signal', id: 'shop::SalesSignals.order_shipped' })
  fireEvent.click(screen.getByRole('button', { name: /Shipment\.prepare/ }))
  expect(onNavigate).toHaveBeenCalledWith({ view: 'action', id: 'shop::Shipment.prepare' })
})

test('a resource says which action leads from one state to another', () => {
  const { onNavigate } = show({ kind: 'resource', id: 'shop::Order' })
  const text = screen.getByLabelText('Details').textContent
  expect(text).toContain('New recordPlace an orderplaced')
  expect(text).toContain('placedstartConfirm the paymentHas the money')
  expect(text).toContain('shippedOn its wayend')
  expect(text).toContain('Every change is recorded')
  fireEvent.click(screen.getByRole('button', { name: /Confirm the payment/ }))
  expect(onNavigate).toHaveBeenCalledWith({ view: 'action', id: 'shop::Order.confirm' })
})

test('a step of an extension says what happens in each case', () => {
  const search = model.actions.get('shop::Product.search')!
  show({ kind: 'step', action: search.id, step: stepOf(search, 'run') })
  const text = screen.getByLabelText('Details').textContent
  expect(text).toContain('Use the cache for 5 minutes')
  expect(text).toContain('when it is notRead the data, and keep the result')
  expect(text).toContain('clears itProduct.restock')
})

test('the focus goes back when it closes', () => {
  const opener = document.body.appendChild(document.createElement('button'))
  opener.focus()
  show({ kind: 'resource', id: 'shop::Order' })
  screen.getByRole('button', { name: 'Close' }).focus()
  cleanup()
  expect(document.activeElement).toBe(opener)
  opener.remove()
})
