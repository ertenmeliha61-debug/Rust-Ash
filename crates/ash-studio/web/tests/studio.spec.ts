import { expect, test as base, type Page } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { writeFileSync } from 'node:fs'
import type { Action, Blueprint, Labels, LogicNode, Part, Problem, ReactorStep, Spoken, Text } from '../src/blueprint.ts'
import { report, shop } from '../src/fixtures/shop.ts'
import { en, type PhraseKey } from '../src/i18n/en.ts'
import { ja } from '../src/i18n/ja.ts'
import { ko } from '../src/i18n/ko.ts'
import { zhCN } from '../src/i18n/zh-CN.ts'
import { zhTW } from '../src/i18n/zh-TW.ts'
import { modelOf } from '../src/lib/model.ts'
import { rowsOf, startsLater, type Report } from '../src/lib/runs.ts'
import { isSameName } from '../src/lib/words.ts'

/** Every test also fails when the page writes an error to the console. */
const test = base.extend<{ blueprint: Blueprint }>({
  page: async ({ page }, use) => {
    const problems: string[] = []
    page.on('pageerror', (error) => problems.push(error.message))
    page.on('console', (message) => message.type() === 'error' && problems.push(message.text()))
    await use(page)
    expect(problems).toEqual([])
  },
  blueprint: async ({ request }, use) => use(await (await request.get('/studio/blueprint.json')).json()),
})

const pathOf = (action: Action) => `/studio#/action/${encodeURIComponent(action.id)}`
const named = (blueprint: Blueprint, id: string) => blueprint.actions.find((action) => action.id.endsWith(`::${id}`))!
const stepsIn = (steps: ReactorStep[]): ReactorStep[] =>
  steps.flatMap((step) => [step, ...stepsIn(step.branches.flatMap((branch) => branch.steps))])

const nodesIn = (nodes: LogicNode[]): LogicNode[] =>
  nodes.flatMap((node) => [node, ...nodesIn(node.branches.flatMap((branch) => branch.nodes))])

const said = (text: Text) => (typeof text === 'string' ? text : text.text)

/** Everything that has to be readable about an action, in English. */
function textsOf(action: Action, { reactors, signals, actions, resources }: Blueprint): string[] {
  const steps = action.stages.flatMap((stage) => stage.steps)
  const links = steps.flatMap((step) => step.links)
  const nameOf = (id: string) => {
    const other = actions.find((action) => action.id === id)!
    return `${resources.find((resource) => resource.id === other.resource)!.name}.${other.name}`
  }
  const ran = reactors.filter((reactor) => links.some(({ kind, id }) => kind === 'reactor' && id === reactor.id))
  const inside = nodesIn([...steps, ...ran.flatMap((reactor) => stepsIn(reactor.steps))].flatMap((step) => step.logic))
  const heard = signals.filter((signal) => links.some(({ kind, id }) => kind === 'signal' && id === signal.id))
  return [
    action.description ?? '',
    ...action.entries.map((entry) => entry.target),
    ...action.triggers.flatMap(({ title, code, timezone, condition, notes }) => [title, code ?? '', timezone ?? '', condition ?? '', ...notes].map(said)),
    ...action.inputs.flatMap((input) => [input.name, ...[input.type, ...input.constraints].map(said)]),
    ...action.stages.flatMap((stage) => [stage.title, stage.summary ?? ''].map(said)),
    ...steps.flatMap((step) => [step.title, step.detail ?? '', ...step.conditions, ...step.notes, ...step.cases.flatMap((one) => [one.when, one.then])].map(said)),
    ...links.flatMap(({ kind, label }) => (typeof label === 'string' || kind === 'reactor' ? [] : [said(label)])),
    ...steps.flatMap((step) => step.policy?.checks.map((check) => said(check.text)) ?? []),
    ...steps.flatMap(({ failure }) => (failure ? [String(failure.status)] : [])),
    ...inside.flatMap(({ title, code, note, failure, branches }) => [title, code ?? '', note ?? '', String(failure?.status ?? ''), ...branches.map(({ label }) => label ?? '')].map(said)),
    ...ran.flatMap((reactor) => [reactor.name, ...reactor.inputs.map((input) => input.name)]),
    ...ran.flatMap((reactor) => stepsIn(reactor.steps).flatMap((step) => [said(step.title), step.name])),
    ...heard.flatMap((signal) => [signal.name, ...signal.heard_by.map(({ action }) => nameOf(action))]),
  ].filter(Boolean)
}

/** Parts that lie on top of each other without being inside of each other, and texts that leave their part or are cut off. */
const flaws = (page: Page) =>
  page.evaluate(() => {
    const nodes = [...document.querySelectorAll('.react-flow__node')]
    const nameOf = (node: Element) => node.textContent!.slice(0, 40)
    const boxes = nodes.map((node) => ({ name: nameOf(node), box: node.getBoundingClientRect() }))
    const isInside = (a: DOMRect, b: DOMRect) =>
      a.left >= b.left - 1 && a.right <= b.right + 1 && a.top >= b.top - 1 && a.bottom <= b.bottom + 1
    const overlaps = boxes.flatMap((one, at) =>
      boxes.slice(at + 1).flatMap((other) => {
        const [a, b] = [one.box, other.box]
        const width = Math.min(a.right, b.right) - Math.max(a.left, b.left)
        const height = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top)
        return width > 1 && height > 1 && !isInside(a, b) && !isInside(b, a) ? [`${one.name} | ${other.name}`] : []
      }),
    )
    const leaving = nodes.flatMap((node) => {
      const box = node.getBoundingClientRect()
      const parts = [...node.querySelectorAll('span, code, p, h2, h3')].filter((part) => part.childElementCount === 0)
      const isCut = (part: Element) => part.scrollWidth > part.clientWidth + 1 && getComputedStyle(part).textOverflow === 'ellipsis'
      return parts.some((part) => part.getBoundingClientRect().right > box.right + 1 || isCut(part)) ? [nameOf(node)] : []
    })
    return { overlaps, leaving }
  })

/** The names of a field and of everything in it. */
const namesOf = ({ name, labels, parts }: { name: string; labels: Labels; parts: Part[] }): string[] => [
  name,
  ...Object.values(labels),
  ...parts.flatMap(namesOf),
]
/** Texts in the tables of fields that do not fit, or a page that is wider than its place. */
const tooWide = (page: Page) =>
  page.locator('main section').evaluateAll((sections) => {
    const parts = sections.flatMap((section) => [section, ...section.querySelectorAll('th, td, dt, dd, p, header')])
    return parts.filter((part) => part.scrollWidth > part.clientWidth + 1).map((part) => part.textContent!.slice(0, 60))
  })

const words = (text: string) => text.replace(/\s+/g, ' ').trim()

test('every action is on the map, in the list, and shown with all of its logic', async ({ page, blueprint }) => {
  test.setTimeout(120_000)
  expect(blueprint.actions.length).toBeGreaterThan(30)
  await page.goto('/studio')
  const canvas = page.locator('.react-flow')
  await expect(canvas).toBeVisible()
  const topics = canvas.locator('.react-flow__node')
  const { domains, resources, actions } = blueprint
  // The app itself, and the names of the signals between the actions
  const signals = new Set(blueprint.signals.flatMap((signal) => signal.emitted_by.map((from) => `${signal.id} ${from}`)))
  await expect(topics).toHaveCount(1 + domains.length + resources.length + actions.length + signals.size)
  expect(await flaws(page)).toEqual({ overlaps: [], leaving: [] })
  // What people call them is next to the names in the code, on the map and in the list.
  const list = words((await page.getByRole('navigation', { name: 'Actions' }).allTextContents()).join(' '))
  const map = words((await topics.allTextContents()).join(' '))
  const labels = [...domains, ...resources, ...actions].flatMap(({ name, labels }) => (isSameName(name, labels['en']!) ? [] : labels['en']!))
  expect(labels.length).toBeGreaterThan(15)
  expect(labels.filter((label) => !map.includes(label) || !list.includes(label))).toEqual([])

  for (const action of actions) {
    await test.step(action.id, async () => {
      await page.goto(pathOf(action))
      await expect(page.getByRole('heading', { level: 1 })).toHaveText(action.name)
      await expect(page.locator('[aria-current="page"], [aria-current="true"]').filter({ hasText: action.name }).first()).toBeVisible()
      const rows = await canvas.locator('button[data-row]').evaluateAll((rows) => rows.map((row) => row.getAttribute('data-row')))
      const steps = action.stages.flatMap((stage) => stage.steps)
      expect(rows).toEqual(steps.map((step) => step.id))
      // Every way out begins at the line that leads to it.
      const failing = nodesIn(steps.flatMap((step) => step.logic)).filter((node) => node.failure)
      const loose = await canvas.evaluate((canvas, ids) => {
        const middles = (selector: string) => [...canvas.querySelectorAll(selector)].map((element) => element.getBoundingClientRect()).map(({ top, height }) => top + height / 2)
        const dots = middles('circle')
        return ids.filter((id) => !dots.some((dot) => Math.abs(dot - middles(`.react-flow__node [data-row="${id}"] > svg`)[0]!) < 2))
      }, failing.map((node) => node.id))
      expect(loose).toEqual([])
      const shown = words((await canvas.locator('.react-flow__node').allTextContents()).join(' '))
      const missing = textsOf(action, blueprint).filter((text) => !shown.includes(words(text)))
      expect(missing).toEqual([])
      expect(await flaws(page)).toEqual({ overlaps: [], leaving: [] })
    })
  }
})

test('the data model has every resource with its fields', async ({ page, blueprint }) => {
  await page.goto('/studio#/data')
  const nodes = page.locator('.react-flow__node')
  await expect(nodes.first()).toBeVisible()
  const shown = words((await nodes.allTextContents()).join(' '))
  for (const { name, fields } of blueprint.resources) {
    const texts = fields.flatMap((field) => [field.name, isSameName(field.name, field.labels['en']!) || field.labels['en'], field.description, ...field.constraints.map(said)])
    expect([name, ...texts].filter((text) => typeof text === 'string' && !shown.includes(words(text)))).toEqual([])
  }
  expect(await flaws(page)).toEqual({ overlaps: [], leaving: [] })
})

test('the fields of every action are shown with all of their names', async ({ page, blueprint }) => {
  test.setTimeout(120_000)
  for (const action of blueprint.actions) {
    await test.step(action.id, async () => {
      await page.goto(`${pathOf(action)}/fields`)
      await expect(page.getByRole('heading', { level: 1 })).toHaveText(action.name)
      const shown = async (region: string) => words((await page.getByRole('region', { name: region }).allTextContents()).join(' '))
      const [sent, returned] = [await shown('Fields to send'), await shown('Fields that come back')]
      expect([...action.inputs.flatMap(namesOf), ...action.parameters].filter((name) => !sent.includes(name))).toEqual([])
      expect(action.output.fields.flatMap(namesOf).filter((name) => !returned.includes(name))).toEqual([])
      if (action.output.status) expect(returned).toContain(`HTTP ${action.output.status}`)
      expect(await tooWide(page)).toEqual([])
    })
  }
})

test('the end of the logic leads to the fields, and one gets back from there', async ({ page, blueprint }) => {
  const place = named(blueprint, 'Order.place')
  await page.goto(pathOf(place))
  const end = page.getByRole('region', { name: 'Fields that come back' })
  await expect(end).toContainText('shippingShipping feedecimal')
  await end.getByRole('button').click()
  await expect(page.getByRole('table', { name: 'Fields to send' })).toBeVisible()
  await expect(page.getByRole('row', { name: /^status OrderStatus/ })).toContainText('one of paid, shipped, delivered or cancelled')
  const nodes = page.locator('.react-flow__node')
  await page.getByRole('link', { name: 'Back to the logic' }).click()
  await expect(nodes.first()).toBeVisible()
  // The list leads to the logic as well, also for the action whose fields are shown.
  await page.goto(`${pathOf(place)}/fields`)
  await expect(nodes).toHaveCount(0)
  await page.getByRole('navigation', { name: 'Actions' }).locator('[aria-current="page"]').click()
  await expect(nodes.first()).toBeVisible()
})

test('the types are valid, and say what the backend answers', async ({ request, blueprint }, info) => {
  const types = await (await request.get('/studio/types.ts')).text()
  const products = await (await request.get('/api/products?fields=id,name,price,stock')).json()
  const file = (name: string, text: string) => {
    writeFileSync(info.outputPath(name), text)
    return info.outputPath(name)
  }
  const compile = (...files: string[]) => execFileSync('npx', ['tsc', '--ignoreConfig', '--noEmit', '--strict', ...files], { encoding: 'utf8', stdio: 'pipe' })
  const use = `import type { ProductsReadResponse, OrdersPlaceRequest } from './types.ts'
    export const page: { data: Pick<ProductsReadResponse['data'][number], 'id' | 'name' | 'price' | 'stock'>[] } & Omit<ProductsReadResponse, 'data'> = ${JSON.stringify(products)}
    export const order: OrdersPlaceRequest = { lines: [{ product_id: page.data[0]!.id, quantity: 1 }], card: 'tok_visa' }`
  const files = [file('types.ts', types), file('use.ts', use)]
  expect(compile('--allowImportingTsExtensions', ...files)).toBe('')
  expect(named(blueprint, 'Order.place').typescript).toContain('export interface OrdersPlaceRequest {')
  expect(() => compile('--allowImportingTsExtensions', files[0]!, file('wrong.ts', use.replace('quantity: 1', "quantity: '1'")))).toThrow()
})

test('a step says how it fails and where it was written', async ({ page, blueprint }) => {
  await page.goto(pathOf(named(blueprint, 'Product.reprice')))
  await page.getByRole('button', { name: 'Check that discontinued_at has no value' }).click()
  const inspector = page.getByRole('complementary').last()
  await expect(inspector).toContainText('is not sold any more')
  await expect(inspector).toContainText(/backend\/catalog\.rs:\d+/)
  await expect(inspector.locator('pre').last()).toContainText('validate attributes_absent(:discontinued_at)')
  // The way out stays next to it, and is not under the inspector.
  const exit = page.getByRole('button', { name: /422 Invalid input.*is not sold any more/ })
  const panel = (await inspector.boundingBox())!
  await expect
    .poll(async () => {
      const { x, width } = (await exit.boundingBox())!
      return x + width
    })
    .toBeLessThanOrEqual(panel.x)
  await page.keyboard.press('Escape')
  await expect(page.getByText(/backend\/catalog\.rs/)).toHaveCount(0)
})

test('what is inside of functions and SQL is shown, and leads to what it uses', async ({ page, blueprint }) => {
  const nodes = page.locator('.react-flow__node')
  const inspector = page.getByRole('complementary').last()
  await page.goto(pathOf(named(blueprint, 'Report.close_month')))
  const card = page.getByRole('region', { name: 'Run', exact: true })
  for (const line of [/^Refuse it.*is closed already.*422$/, /^Insert into monthly_sales/, /^Only where.*NOT EXISTS/]) {
    await expect(card.getByRole('paragraph').filter({ hasText: line }).first()).toBeVisible()
  }
  await expect(nodes.filter({ hasText: /^422 Invalid input.*is closed already/ })).toBeVisible()

  await page.goto(pathOf(named(blueprint, 'Report.restock_plan')))
  await nodes.getByRole('button', { name: 'Call a function' }).click()
  await expect(inspector.getByRole('heading', { name: 'What the function does' })).toBeVisible()
  await expect(inspector).toContainText('How many of it were sold in the last two weeks')
  await card.getByRole('button', { name: 'Run restock of Product' }).click()
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('restock')

  // A step of a reactor
  await page.goto(pathOf(named(blueprint, 'Order.place')))
  await expect(nodes.filter({ hasText: 'Some("tok_declined")' }).last()).toContainText('was declined')
})

test('actions are found by any of their names', async ({ page }) => {
  await page.goto('/studio')
  await expect(page.locator('.react-flow__node').first()).toBeVisible()
  await page.keyboard.press('/')
  await expect(page.getByPlaceholder('Search actions')).toBeFocused()
  await page.keyboard.type('placeOrder')
  await page.keyboard.press('Enter')
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('place')
  // People may look for what they call it, in their own language.
  await expect(page.getByPlaceholder('Search actions')).toBeFocused()
  await page.keyboard.type('환불')
  await page.keyboard.press('Enter')
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('refund')
})

test('the examples of how to call it work', async ({ page, blueprint, request }) => {
  const place = named(blueprint, 'Order.place')
  await page.goto(pathOf(place))
  await page.getByRole('button', { name: 'How it is called' }).click()
  const example = await page.locator('pre', { hasText: 'curl' }).first().innerText()
  const [, url] = /curl '([^']+)'/.exec(example)!
  const data = JSON.parse(/--json '([^]*)'/.exec(example)![1]!)
  const answer = await request.post(url!, { data, headers: { 'x-user': 'ada' } })
  // Everything has the right form, only that no card is called `example`.
  expect((await answer.json()).errors.map(({ field }: { field: string }) => field)).toEqual(['card'])
})

test('what is new in the backend shows up by itself', async ({ page, blueprint }) => {
  let current = blueprint
  await page.route('**/blueprint.json', (route) => route.fulfill({ json: current }))
  await page.goto('/studio')
  await expect(page.locator('.react-flow__node').first()).toBeVisible()
  await expect(page.getByText('new', { exact: true })).toHaveCount(0)

  const read = named(blueprint, 'Order.read')
  const added: Action = { ...read, id: read.id.replace('.read', '.export_all'), name: 'export_all', primary: false }
  const problem: Problem = { kind: 'mistake', resource: read.resource, member: null, message: 'there is no such field', source: null }
  current = {
    ...blueprint,
    app: { ...blueprint.app, revision: 'another' },
    actions: [...blueprint.actions, added],
    problems: [problem],
  }
  const node = page.locator('.react-flow__node', { hasText: 'export_all' })
  await expect(node).toContainText('new')
  await page.getByText('There is a mistake in the definitions').click()
  await expect(page.getByText('there is no such field')).toBeVisible()
  await node.getByRole('button').click()
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('export_all')
})

test('it fits on a phone', async ({ page, blueprint }) => {
  await page.setViewportSize({ width: 375, height: 800 })
  await page.goto(pathOf(named(blueprint, 'Order.ship')))
  await expect(page.locator('.react-flow__node').first()).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(375)
  // The cards from top to bottom are not cut off.
  const card = page.getByRole('region', { name: 'Check the input' })
  const sides = async () => {
    const { x, width } = (await card.boundingBox())!
    return x >= 8 && x + width <= 375 - 8
  }
  // The cards are there a moment before the canvas has moved them to their place.
  await expect.poll(sides).toBe(true)
  for (const id of ['Order.read', 'Order.place']) {
    await page.goto(`${pathOf(named(blueprint, id))}/fields`)
    await expect(page.getByRole('table', { name: 'Fields that come back' })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(375)
    expect(await tooWide(page)).toEqual([])
  }
  // Also what functions do has to fit.
  await page.goto(pathOf(named(blueprint, 'Report.close_month')))
  const run = page.getByRole('region', { name: 'Run', exact: true })
  await expect.poll(async () => (await run.boundingBox())?.width).toBeLessThanOrEqual(375 - 16)
  await expect(run).toContainText('Insert into monthly_sales')
  expect((await flaws(page)).leaving).toEqual([])
  // So do the runs, with a card for each row.
  await withExtensions(page)
  await page.goto('about:blank')
  await checkRuns(page, shop, report(), 'Runs')
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(375)
  await page.unrouteAll()
  await page.goto('about:blank')
  await page.goto(pathOf(named(blueprint, 'Report.close_month')))
  await page.getByRole('button', { name: 'Open the list of actions' }).click()
  await page.getByRole('link', { name: /restock/ }).or(page.getByRole('button', { name: /restock/ })).first().click()
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('restock')
  // The list is closed again, so the bar says where one is.
  await expect(page.getByText('Product.restock', { exact: true })).toBeVisible()
})

/** What extensions say in a document. */
function spokenIn(json: unknown): Spoken[] {
  if (!json || typeof json !== 'object') return []
  return [...('texts' in json ? [json as Spoken] : []), ...Object.values(json).flatMap(spokenIn)]
}
/** The English sentences of the studio and of extensions in a document, without those that are only names and code. */
function sentencesIn(json: unknown, id: string): string[] {
  const spoken = spokenIn(json).filter(({ texts }) => texts[id] !== texts['en'])
  return [...phrasesIn(json), ...spoken.map(({ text }) => text).filter((text) => text.includes(' '))]
}
function phrasesIn(json: unknown, found = new Set<string>()): Set<string> {
  if (json && typeof json === 'object') {
    if ('phrase' in json && 'text' in json && /[a-z]/i.test(en.phrases[json.phrase as PhraseKey].replace(/\{\w+\}/g, ''))) {
      if (String(json.text).includes(' ')) found.add(String(json.text))
    }
    Object.values(json).forEach((value) => phrasesIn(value, found))
  }
  return found
}

/** The backend of the fixture, which has one of everything that extensions can add. */
async function withExtensions(page: Page) {
  await page.route('**/blueprint.json', (route) => route.fulfill({ json: shop }))
  await page.route('**/runs.json', (route) => route.fulfill({ json: report() }))
}
/** The page about the runs, with a row for everything that starts by itself or later. */
async function checkRuns(page: Page, blueprint: Blueprint, { runs }: Report, title: string) {
  await page.goto('/studio#/runs')
  const table = page.getByRole('table', { name: title })
  const rows = rowsOf(modelOf(blueprint), runs)
  await expect(table.locator('tbody tr')).toHaveCount(rows.length)
  expect(await tooWide(page)).toEqual([])
  return { table, rows }
}

test('what extensions add is shown with the action, on the map and in the data model', async ({ page }) => {
  await withExtensions(page)
  const nodes = page.locator('.react-flow__node')
  for (const action of shop.actions) {
    await test.step(action.id, async () => {
      await page.goto(pathOf(action))
      await expect(page.getByRole('heading', { level: 1 })).toHaveText(action.name)
      const shown = words((await nodes.allTextContents()).join(' '))
      expect(textsOf(action, shop).filter((text) => !shown.includes(words(text)))).toEqual([])
      expect(await flaws(page)).toEqual({ overlaps: [], leaving: [] })
    })
  }
  await page.goto(pathOf(shop.actions.find(({ name }) => name === 'search')!))
  await expect(nodes.filter({ hasText: '429 Too many calls' })).toBeVisible()
  await expect(nodes.filter({ hasText: 'clears it' })).toContainText('Product.restock')
  await page.goto('/studio#/data')
  const order = nodes.filter({ hasText: 'Every change is recorded' })
  await expect(order).toContainText(/placedstart.*Confirm the payment.*Has the money/)
  expect(await flaws(page)).toEqual({ overlaps: [], leaving: [] })
})

test('limits, caches, jobs and webhooks of the shop are shown where they happen', async ({ page, blueprint }) => {
  const nodes = page.locator('.react-flow__node')
  await page.goto(pathOf(named(blueprint, 'Order.place')))
  // Whoever is refused before does not count.
  await expect(page.getByRole('region', { name: 'Right before it starts' })).toContainText('At most 10 times per minute for each user')
  await expect(nodes.filter({ hasText: /^429 Too many calls/ })).toBeVisible()

  // All actions that clear the cache are in one card.
  await page.goto(pathOf(named(blueprint, 'Product.search')))
  const clearing = nodes.filter({ hasText: /^clears the cache/ })
  await expect(clearing).toHaveCount(1)
  await clearing.getByRole('button', { name: 'Open Product.reprice' }).click()
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('reprice')
  await expect(page.getByRole('region', { name: 'Once it has worked' })).toContainText('Clear the cache of Product')

  await page.goto(pathOf(named(blueprint, 'Order.send_receipt')))
  await nodes.first().getByRole('button', { name: 'Open Order.open' }).click()
  await expect(page.getByRole('region', { name: 'After the write' })).toContainText('Run “Send the receipt” in the background')

  await page.goto(pathOf(named(blueprint, 'Payment.hear_provider')))
  await expect(nodes.first()).toContainText('/webhooks/stripe')
  await expect(page.getByRole('region', { name: 'Check who may do this' })).toContainText('never when it starts by itself')
  await page.goto(pathOf(named(blueprint, 'Shipment.prepare')))
  await expect(page.getByRole('paragraph').filter({ hasText: 'Call the other system CARRIER' })).toContainText('POST /parcels')
})

test('states, archives and files of the shop are shown with what they refuse', async ({ page, blueprint, request }) => {
  const nodes = page.locator('.react-flow__node')
  const inspector = page.getByRole('complementary').last()
  await page.goto('/studio#/data')
  const order = nodes.filter({ hasText: /^OrderSales/ })
  await expect(order).toContainText(/paidstart.*Ship ordershipped.*Cancel ordercancelled.*shipped.*Complete orderdelivered/)
  await order.getByRole('button').first().click()
  await inspector.getByRole('button', { name: 'Ship order' }).click()
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('ship')
  await page.getByRole('button', { name: 'Order goes from Paid to Shipped' }).click()
  await expect(inspector).toContainText('can not go from delivered to shipped')

  // It is found where it is, and not with the primary read.
  await page.goto(pathOf(named(blueprint, 'Review.restore')))
  await expect(nodes.filter({ hasText: /^calls/ })).toContainText('Review.read_archived')

  // JSON has no files, so there is only one way to call it, and the example of it works.
  const photo = named(blueprint, 'Product.change_photo')
  expect(photo.entries.map(({ protocol }) => protocol)).toEqual(['files'])
  await page.goto(pathOf(photo))
  await page.getByRole('button', { name: 'How it is called' }).click()
  await expect(page.locator('pre', { hasText: 'curl' })).toContainText("-F 'photo=@photo.png'")
  const [product] = (await (await request.get('/api/products?fields=id')).json()).data
  const target = photo.entries[0]!.target.replace('{key}', product.id)
  const send = (buffer: Buffer) =>
    request.post(target, { headers: { 'x-user': 'sam' }, multipart: { photo: { name: 'photo.png', mimeType: 'image/png', buffer } } })
  expect((await send(Buffer.from('\x89PNG\r\n\x1a\n a photo', 'latin1'))).status()).toBe(200)
  expect((await send(Buffer.from('no photo'))).status()).toBe(422)
  await page.goto(`${pathOf(photo)}/fields`)
  await expect(page.getByRole('region', { name: 'Fields to send' })).toContainText('multipart/form-data')
})

test('actions that start by themselves are marked, and have a row that leads to them', async ({ page, blueprint, request }) => {
  const check = async (blueprint: Blueprint, report: Report) => {
    await page.goto('/studio#/')
    await expect(page.locator('.react-flow__node').first()).toBeVisible()
    const marked = blueprint.actions.filter(({ triggers }) => triggers.length)
    const list = page.getByRole('navigation', { name: 'Actions' })
    await expect(list.getByRole('img', { name: /^Starts: / })).toHaveCount(marked.length)
    await expect(page.locator('.react-flow__node').getByRole('img', { name: /^Starts: / })).toHaveCount(marked.length)
    expect(startsLater(modelOf(blueprint))).toBe(true)
    await expect(page.getByRole('link', { name: 'Runs', exact: true })).toHaveCount(1)
    const { table, rows } = await checkRuns(page, blueprint, report, 'Runs')
    await table.getByRole('link').first().click()
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(rows[0]!.action.name)
  }
  const running: Report = await (await request.get('/studio/runs.json')).json()
  expect(running.queue).toBe('works')
  await check(blueprint, running)
  await page.goto('/studio#/runs')
  await expect(page.getByRole('row', { name: /Order\.send_receipt/ })).toContainText('After Order.open')
  const monthly = page.getByRole('row', { name: /Report\.close_last_month/ })
  await expect(monthly).toContainText('On the 1st of each month at 03:00')
  // The time in the zone of the reader, and how long that is from now
  await expect(monthly).toContainText(/, 20\d\d.*in \d+ (hour|day|minute)/)
  await withExtensions(page)
  await page.goto('about:blank')
  await check(shop, report())
  await page.goto('/studio#/runs')
  const failed = page.getByRole('row', { name: /Every 10 minutes/ })
  await expect(failed).toContainText('Failed')
  await expect(failed).toContainText('3 failed')
})

for (const [id, locale, language] of [
  ['ko', 'ko-KR', ko],
  ['ja', 'ja-JP', ja],
  ['zh-TW', 'zh-TW', zhTW],
  ['zh-CN', 'zh-CN', zhCN],
] as const) {
  test.describe(id, () => {
    test.use({ locale })
    test('everything is in the language of the browser, and has enough room', async ({ page, blueprint }) => {
      test.setTimeout(120_000)
      await page.goto('/studio')
      await expect(page.locator('html')).toHaveAttribute('lang', id)
      await expect(page.getByRole('link', { name: language.ui.data_model })).toBeVisible()
      const nodes = page.locator('.react-flow__node')
      await test.step('the map', async () => {
        const shown = words((await nodes.allTextContents()).join(' | '))
        const { domains, resources, actions } = blueprint
        const missing = [...domains, ...resources, ...actions].filter((one) => !one.labels[id] || !shown.includes(one.labels[id]))
        expect(missing.map((one) => one.id)).toEqual([])
        expect(await flaws(page)).toEqual({ overlaps: [], leaving: [] })
      })
      await test.step('the data model', async () => {
        await page.goto('/studio#/data')
        const names = blueprint.resources.flatMap(({ fields }) => fields.flatMap((field) => field.labels[id] ?? []))
        expect(names.length).toBeGreaterThan(30)
        await expect(nodes.filter({ hasText: names[1]! }).first()).toBeVisible()
        const shown = words((await nodes.allTextContents()).join(' | '))
        expect(names.filter((name) => !shown.includes(name))).toEqual([])
        expect(await flaws(page)).toEqual({ overlaps: [], leaving: [] })
      })
      await test.step('extensions', async () => {
        await withExtensions(page)
        await page.goto('about:blank')
        for (const action of shop.actions) {
          await page.goto(pathOf(action))
          await expect(page.getByRole('heading', { level: 1 })).toHaveText(action.name)
          await expect(nodes.first()).toContainText(language.ui.how_it_is_called)
          const shown = words((await nodes.allTextContents()).join(' | '))
          expect(sentencesIn([action.stages, action.triggers], id).filter((sentence) => shown.includes(sentence))).toEqual([])
          expect(await flaws(page)).toEqual({ overlaps: [], leaving: [] })
        }
        await checkRuns(page, shop, report(), language.ui.runs)
        await page.unrouteAll()
        await page.goto('about:blank')
      })
      for (const action of blueprint.actions) {
        await test.step(action.id, async () => {
          await page.goto(pathOf(action))
          await expect(page.getByRole('heading', { level: 1 })).toHaveText(action.name)
          await expect(nodes.first()).toContainText(language.ui.how_it_is_called)
          const shown = words((await nodes.allTextContents()).join(' | '))
          // What clients get is the same in all languages.
          const messages = JSON.stringify(action.stages.flatMap((stage) => stage.steps.map((step) => step.failure?.message)))
          const english = sentencesIn([action.stages, action.triggers], id).filter((sentence) => shown.includes(sentence) && !messages.includes(sentence))
          expect(english).toEqual([])
          expect(await flaws(page)).toEqual({ overlaps: [], leaving: [] })
          await page.goto(`${pathOf(action)}/fields`)
          await expect(page.getByRole('region', { name: language.ui.fields_returned })).toBeVisible()
          expect(await tooWide(page)).toEqual([])
        })
      }
    })
  })
}

test('extensions say everything in all languages', ({ blueprint }) => {
  const languages = ['ko', 'ja', 'en', 'zh-TW', 'zh-CN']
  expect(spokenIn(blueprint).length).toBeGreaterThan(20)
  const missing = spokenIn(blueprint).filter(({ texts }) => languages.some((id) => !texts[id]))
  expect(missing.map(({ text }) => text)).toEqual([])
})

test('a swipe moves the canvas wherever it begins, and never leaves the page', async ({ page, blueprint }) => {
  await page.addInitScript(() => {
    const left: string[] = []
    Object.assign(window, { left })
    // What the page does not keep for itself is up to the browser, which goes back.
    addEventListener('wheel', (event) => setTimeout(() => event.defaultPrevented || left.push(String((event.target as Element).className))), { capture: true, passive: true })
  })
  const place = pathOf(named(blueprint, 'Order.place'))
  const overscroll = () => page.evaluate(() => ['html', 'body'].map((name) => getComputedStyle(document.querySelector(name)!).overscrollBehaviorX))
  const x = () => page.locator('.react-flow__viewport').evaluate((canvas) => new DOMMatrix(getComputedStyle(canvas).transform).e)
  for (const path of ['/studio', '/studio#/data', place]) {
    await page.goto(path)
    await expect(page.locator('.react-flow__node').first()).toBeVisible()
    expect(await overscroll()).toEqual(['none', 'none'])
    // It goes to its first place a moment after the cards are there.
    await expect.poll(x).not.toBe(0)
    for (const spot of ['.react-flow__pane', '.react-flow__controls, .react-flow__panel', '.react-flow__attribution']) {
      await page.locator(spot).first().hover({ position: { x: 8, y: 8 }, force: true })
      const before = await x()
      await page.mouse.wheel(-40, 0)
      await expect.poll(async () => (await x()) - before, { message: `${path} ${spot}` }).toBeCloseTo(40)
    }
  }
  expect(await page.evaluate(() => (window as unknown as { left: string[] }).left)).toEqual([])
  // Pages without a canvas behave like all others.
  await page.goto(`${place}/fields`)
  await expect(page.getByRole('table').first()).toBeVisible()
  expect(await overscroll()).toEqual(['auto', 'auto'])
})

test('the language can be changed at any time, and is kept', async ({ page, blueprint }) => {
  await page.goto(pathOf(named(blueprint, 'Product.reprice')))
  await page.getByRole('button', { name: 'Check that discontinued_at has no value' }).click()
  await page.getByLabel('Language').selectOption('한국어')
  await expect(page.getByRole('button', { name: 'discontinued_at 값이 없는지 확인' })).toBeVisible()
  await expect(page.getByRole('complementary').last()).toContainText('통과하지 못하면')
  // The cards have other sizes now.
  expect(await flaws(page)).toEqual({ overlaps: [], leaving: [] })
  await page.reload()
  await expect(page.getByRole('button', { name: 'discontinued_at 값이 없는지 확인' })).toBeVisible()
  await page.getByLabel('언어').selectOption('日本語')
  await expect(page.getByRole('button', { name: 'discontinued_at に値がないことを確認' })).toBeVisible()
})

test('nothing is too small to read', async ({ page, blueprint }) => {
  const place = pathOf(named(blueprint, 'Order.place'))
  const extended = [...shop.actions.filter(({ triggers }) => triggers.length).map(pathOf), '/studio#/runs', '/studio#/data']
  for (const path of ['/studio', '/studio#/data', place, `${place}/fields`, pathOf(named(blueprint, 'Report.close_month')), ...extended]) {
    if (path === extended[0]) {
      await withExtensions(page)
      await page.goto('about:blank')
    }
    await page.goto(path)
    await expect(page.locator('.react-flow__node, table').first()).toBeVisible()
    const [smallest, zoom] = await page.evaluate(() => {
      const texts = [...document.querySelectorAll('body *')].filter((element) => [...element.childNodes].some((node) => node.nodeType === 3 && node.textContent!.trim()))
      const canvas = document.querySelector('.react-flow__viewport')
      const scale = canvas ? new DOMMatrix(getComputedStyle(canvas).transform).a : 1
      return [Math.min(...texts.map((element) => parseFloat(getComputedStyle(element).fontSize))), scale]
    })
    expect(smallest).toBeGreaterThanOrEqual(13)
    expect(zoom).toBeGreaterThanOrEqual(0.9)
  }
})
