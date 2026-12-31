import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { namesOf, StudioView, useBlueprint, type StudioProps } from './embed.tsx'
import { shop } from './fixtures/shop.ts'

const fetched = vi.fn(async (_: RequestInfo | URL) => new Response(JSON.stringify(shop)))
beforeEach(() => vi.stubGlobal('fetch', fetched))
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  fetched.mockClear()
})

const place = { view: 'action', id: 'shop::Order.place' } as const
const props = (more: Partial<StudioProps> = {}): StudioProps => ({
  base: '/admin/studio/',
  route: { ...place, tab: 'fields' },
  onNavigate: vi.fn(),
  hrefOf: (route) => `/admin/dev/${route.view}`,
  language: 'ko',
  theme: 'dark',
  ...more,
})
const documentNow = () => [document.title, document.documentElement.outerHTML.split('<body')[0], location.href, localStorage.length]

test('it leaves the document alone, and the page around it decides where a link leads', async () => {
  document.title = 'Admin'
  const before = documentNow()
  const given = props({ besideAction: ({ name }) => <a href="/records">Records of {name}</a> })
  const { rerender } = render(<StudioView {...given} />)
  const back = await screen.findByRole('link', { name: '로직으로 돌아가기' })
  expect(back.getAttribute('href')).toBe('/admin/dev/action')
  expect(screen.getByText('Records of place')).toBeTruthy()
  const root = document.querySelector<HTMLElement>('.ash-studio')!
  expect([root.lang, root.dataset['theme']]).toEqual(['ko', 'dark'])

  // In a new tab, it is a matter of the browser.
  back.addEventListener('click', (event) => event.metaKey && event.preventDefault())
  fireEvent.click(back, { metaKey: true })
  expect(given.onNavigate).not.toHaveBeenCalled()
  fireEvent.click(back)
  expect(given.onNavigate).toHaveBeenCalledExactlyOnceWith(place)

  rerender(<StudioView {...given} language="zh-TW" theme="light" />)
  expect(screen.getByRole('link', { name: '回到邏輯' })).toBeTruthy()
  expect([root.lang, root.dataset['theme']]).toEqual(['zh-TW', 'light'])
  expect(documentNow()).toEqual(before)
})

test('a click on another action is up to the page around it, and Escape closes the inspector', async () => {
  const given = props({ route: { view: 'data' }, language: 'en', besideResource: ({ name }) => <span>Records of {name}</span> })
  const { rerender } = render(<StudioView {...given} />)
  const order = (await screen.findAllByRole('button', { name: /^Order/ })).find((button) => !button.closest('[aria-hidden]'))!
  fireEvent.click(order)
  const inspector = screen.getByRole('complementary')
  expect(inspector.textContent).toContain('Records of Order')
  // The same route in another object is no other place.
  rerender(<StudioView {...given} route={{ view: 'data' }} />)
  fireEvent.click(screen.getByRole('button', { name: /Order\.place$/ }))
  expect(given.onNavigate).toHaveBeenCalledExactlyOnceWith(place)

  // The search belongs to somebody else.
  const slash = new KeyboardEvent('keydown', { key: '/', cancelable: true, bubbles: true })
  act(() => void document.body.dispatchEvent(slash))
  expect(slash.defaultPrevented).toBe(false)
  fireEvent.keyDown(document.body, { key: 'Escape' })
  expect(screen.queryByRole('complementary')).toBeNull()
})

test('the document is read once for everybody, and says what people call the actions', async () => {
  const seen: (string | undefined)[] = []
  function Palette() {
    seen.push(useBlueprint('/other/')?.app.name)
    return null
  }
  render(
    <>
      <Palette />
      <StudioView {...props({ base: '/other/' })} />
    </>,
  )
  await waitFor(() => expect(seen.at(-1)).toBe('Shop'))
  expect(fetched.mock.calls.map(([url]) => url)).toEqual(['/other/blueprint.json'])
  expect(namesOf(shop, 'ko').find(({ id }) => id === place.id)).toEqual({ id: place.id, resource: 'Order', name: 'place', label: '주문하기', type: 'action' })
})
