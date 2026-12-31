import type {
  Action,
  Blueprint,
  Check,
  Entry,
  Failure,
  Field,
  Input,
  LogicNode,
  Part,
  Problem,
  ReactorStep,
  Resource,
  Returned,
  Sentence,
  Spoken,
  Stage,
  StageKind,
  Step,
  StepKind,
  Text,
  Trigger,
} from '../blueprint.ts'
import type { PhraseKey } from '../i18n/en.ts'
import type { Report, Run } from '../lib/runs.ts'

/** A small shop, written by hand, to work on the page without a backend. */

const said = (phrase: PhraseKey, values: Sentence['values'], text: string): Sentence => ({ phrase, text, values })
/** What an extension says, in Korean, Japanese, English, Traditional and Simplified Chinese. */
const spoken = (texts: [string, string, string, string, string], values: Spoken['values'] = {}): Spoken => {
  const [ko, ja, en, tw, cn] = texts
  const filled = (value: Spoken['values'][string]) => (typeof value === 'string' ? value : 'text' in value ? value.text : '')
  const text = en.replace(/\{(\w+)\}/g, (_, name: string) => filled(values[name]!))
  return { texts: { ko, ja, en, 'zh-TW': tw, 'zh-CN': cn }, text, values }
}
const minutes = (number: number) => spoken(['{number}분', '{number}分', '{number} minutes', '{number} 分鐘', '{number} 分钟'], { number: String(number) })
const trigger = (kind: Trigger['kind'], name: string, title: Spoken, more: Partial<Trigger> = {}): Trigger => ({
  kind,
  name,
  title,
  code: null,
  timezone: null,
  condition: null,
  notes: [],
  ...more,
})
const atLeast = (value: number) => said('at_least', { value: String(value) }, `at least ${value}`)
const characters = (number: number) =>
  said('at_least', { value: said('characters', { number: String(number) }, `${number} characters`) }, `at least ${number} characters`)
const oneOf = (...values: string[]) => said('one_of', { values: { any: values } }, `one of ${values.join(', ')}`)
const pageOf = (type: string) => said('page_of', { type }, `page of ${type}`)

const field = (name: string, type: string, more: Partial<Field> = {}): Field => ({
  name,
  kind: 'attribute',
  type,
  public: true,
  primary_key: false,
  optional: false,
  sensitive: false,
  default: null,
  constraints: [],
  expression: null,
  logic: [],
  unseen: 0,
  labels: {},
  description: null,
  ...more,
})
const id = field('id', 'uuid', { primary_key: true, default: 'Ash.UUID.generate' })
const input = (name: string, type: string, more: Partial<Input> = {}): Input => ({
  name,
  type,
  from: 'argument',
  required: true,
  sensitive: false,
  default: null,
  constraints: [],
  labels: {},
  description: null,
  parts: [],
  ...more,
})
const part = (name: string, type: string, more: Partial<Part> = {}): Part => ({
  name,
  type,
  required: true,
  constraints: [],
  labels: {},
  description: null,
  parts: [],
  ...more,
})
const returned = (name: string, type: string, more: Partial<Returned> = {}): Returned => ({
  name,
  kind: 'attribute',
  type,
  nullable: false,
  always: true,
  labels: {},
  description: null,
  parts: [],
  ...more,
})
const step = (kind: StepKind, title: Text, more: Partial<Step> = {}): Omit<Step, 'id'> => ({
  kind,
  title,
  detail: null,
  description: null,
  notes: [],
  origin: 'action',
  conditions: [],
  cases: [],
  policy: null,
  failure: null,
  options: [],
  links: [],
  source: null,
  logic: [],
  ...more,
})
const check = (effect: Check['effect'], text: string, filters = false): Check => ({ effect, text, filters })
const node = (id: string, kind: LogicNode['kind'], title: Text, code: string | null = null, more: Partial<LogicNode> = {}): LogicNode => ({
  id: `shop::Order.ship/2/0/${id}`,
  kind,
  title,
  code,
  note: null,
  failure: null,
  links: [],
  source: null,
  branches: [],
  ...more,
})
/** What could not be followed, with the sentence that says why. */
const unseen = (id: string, code: string, why: Sentence, more: Partial<LogicNode> = {}) =>
  node(id, 'unseen', said('unseen', {}, 'What happens here is not shown'), code, { note: why, ...more })
const WHY = {
  warehouse: said('unseen_no_implementation', { name: 'Warehouse' }, 'No implementation of Warehouse was found in the source code.'),
  statement: said('unseen_sql', {}, 'This SQL is only put together when it runs.'),
  price: said('unseen_several', { names: { list: ['MemberPrice', 'GuestPrice'] } }, 'It can be any of these: MemberPrice, GuestPrice.'),
}
const problem = (resource: string, member: string, code: string, reason: Sentence): Problem => ({
  kind: 'unseen',
  resource,
  member,
  message: said('unseen_place', { code, reason }, `${code} is not shown. ${reason.text}`),
  source: { file: 'crates/ash-studio/examples/shop/main.rs', line: 101, code: null },
})
const invalid = (message: string | null): Failure => ({ status: 422, code: 'invalid', message })
const forbidden: Failure = { status: 403, code: 'forbidden', message: 'forbidden' }
const stage = (
  kind: StageKind,
  title: Text,
  steps: Omit<Step, 'id'>[],
  in_transaction = false,
  summary: Text | null = null,
): Omit<Stage, 'id'> & { steps: Omit<Step, 'id'>[] } => ({ kind, title, summary, steps: steps as Step[], in_transaction })

const action = (
  resource: string,
  name: string,
  type: Action['type'],
  entries: Entry[],
  stages: ReturnType<typeof stage>[],
  more: Partial<Action> = {},
): Action => {
  const own = `${resource}.${name}`
  return {
    id: own,
    resource,
    name,
    type,
    primary: false,
    labels: {},
    description: null,
    source: { file: 'crates/ash-studio/examples/shop/main.rs', line: 40, code: null },
    entries,
    triggers: [],
    inputs: [],
    parameters: [],
    output: { kind: 'record', type: resource.split('::').at(-1)!, resource, status: 200, fields: [] },
    typescript: null,
    stages: stages.map((stage, at) => ({
      ...stage,
      id: `${own}/${at}`,
      steps: stage.steps.map((step, index) => ({ ...step, id: `${own}/${at}/${index}` })),
    })),
    unseen: 0,
    ...more,
  }
}
const web = (method: string, target: string, graphql: [string, string], tool: string): Entry[] => [
  { protocol: 'rest', method, target, path: null },
  { protocol: 'graphql', method: graphql[0], target: graphql[1], path: '/graphql' },
  { protocol: 'mcp', method: 'tool', target: tool, path: '/mcp' },
]
const rust = (target: string): Entry => ({ protocol: 'rust', method: 'fn', target, path: null })

const reactorStep = (name: string, kind: string, title: string, more: Partial<ReactorStep> = {}): ReactorStep => ({
  id: `shop::Checkout/${name}`,
  name,
  kind,
  title,
  description: null,
  after: [],
  arguments: [],
  max_retries: null,
  undo: false,
  compensate: false,
  conditional: false,
  links: [],
  source: null,
  logic: [],
  branches: [],
  ...more,
})
const after = (...names: string[]) => names.map((name) => `shop::Checkout/${name}`)

const resource = (id: string, domain: string, api_name: string | null, more: Partial<Resource>): Resource => ({
  id,
  name: id.split('::').at(-1)!,
  api_name,
  domain,
  labels: {},
  description: null,
  data_layer: 'Ets',
  source: { file: 'crates/ash-studio/examples/shop/main.rs', line: 12, code: null },
  fields: [],
  relationships: [],
  states: [],
  notes: [],
  ...more,
})

export const shop: Blueprint = {
  format: 1,
  problems: [
    problem('shop::Order', 'ship', 'warehouse.tell(&order, print_label)', WHY.warehouse),
    problem('shop::Order', 'ship', 'sqlx::query(&statement)', WHY.statement),
    problem('shop::Order', 'place', 'pricing.price_of(&product)', WHY.price),
  ],
  app: { name: 'Shop', version: '1.0.0', revision: 'fixture' },
  domains: [
    { id: 'shop::Catalog', name: 'Catalog', labels: {}, description: 'What can be bought', resources: ['shop::Product'] },
    {
      id: 'shop::Sales',
      name: 'Sales', labels: {},
      description: 'Orders, and the money for them',
      resources: ['shop::Customer', 'shop::Order', 'shop::Payment'],
    },
    { id: 'shop::Delivery', name: 'Delivery', labels: {}, description: null, resources: ['shop::Shipment'] },
  ],
  resources: [
    resource('shop::Product', 'shop::Catalog', 'products', {
      description: 'Something to buy.',
      fields: [
        id,
        field('name', 'string', { constraints: [characters(3)] }),
        field('price', 'decimal', { constraints: [atLeast(0)] }),
        field('stock', 'integer', { default: '0', constraints: [atLeast(0)] }),
        field('cost', 'decimal', { public: false, optional: true, sensitive: true }),
        field('available', 'boolean', { kind: 'calculation', expression: 'stock > 0', optional: true }),
      ],
    }),
    resource('shop::Customer', 'shop::Sales', null, {
      fields: [id, field('email', 'string', { sensitive: true }), field('name', 'string')],
      relationships: [
        { name: 'orders', type: 'has_many', destination: 'shop::Order', through: null, on: 'id = customer_id', public: true, labels: {}, description: null },
      ],
    }),
    resource('shop::Order', 'shop::Sales', 'orders', {
      description: 'What somebody has bought.',
      fields: [
        id,
        field('status', 'OrderStatus', { default: ':placed', constraints: [oneOf('placed', 'paid', 'shipped', 'cancelled')] }),
        field('quantity', 'integer', { constraints: [atLeast(1)] }),
        field('total', 'decimal', { kind: 'calculation', expression: 'quantity * product.price', optional: true }),
        field('customer_id', 'uuid'),
        field('product_id', 'uuid'),
      ],
      relationships: [
        { name: 'customer', type: 'belongs_to', destination: 'shop::Customer', through: null, on: 'customer_id = id', public: true, labels: {}, description: null },
        { name: 'product', type: 'belongs_to', destination: 'shop::Product', through: null, on: 'product_id = id', public: true, labels: {}, description: null },
        { name: 'payment', type: 'has_one', destination: 'shop::Payment', through: null, on: 'id = order_id', public: true, labels: {}, description: null },
      ],
      states: [
        {
          field: 'status',
          states: [
            { name: 'placed', initial: true, labels: { ko: '주문됨', ja: '注文済み', en: 'Placed', 'zh-TW': '已下單', 'zh-CN': '已下单' } },
            { name: 'paid', initial: false, labels: { ko: '결제 완료', ja: '支払い済み', en: 'Has the money', 'zh-TW': '已付款', 'zh-CN': '已付款' } },
            { name: 'shipped', initial: false, labels: { ko: '발송됨', ja: '発送済み', en: 'On its way', 'zh-TW': '已出貨', 'zh-CN': '已发货' } },
            { name: 'cancelled', initial: false, labels: { ko: '취소됨', ja: 'キャンセル', en: 'Cancelled', 'zh-TW': '已取消', 'zh-CN': '已取消' } },
          ],
          transitions: [
            { action: 'shop::Order.place', from: [], to: ['placed'] },
            { action: 'shop::Order.confirm', from: ['placed'], to: ['paid'] },
            { action: 'shop::Order.ship', from: ['paid'], to: ['shipped'] },
            { action: 'shop::Order.cancel_forgotten', from: ['placed', 'paid'], to: ['cancelled'] },
          ],
        },
      ],
      notes: [spoken(['모든 변경 내용을 기록합니다', 'すべての変更を記録します', 'Every change is recorded', '所有變更都會留下紀錄', '所有变更都会留下记录'])],
    }),
    resource('shop::Payment', 'shop::Sales', null, {
      fields: [id, field('amount', 'decimal'), field('order_id', 'uuid')],
      relationships: [
        { name: 'order', type: 'belongs_to', destination: 'shop::Order', through: null, on: 'order_id = id', public: true, labels: {}, description: null },
      ],
    }),
    resource('shop::Shipment', 'shop::Delivery', 'shipments', {
      fields: [id, field('tracking_code', 'string'), field('order_id', 'uuid')],
      relationships: [
        { name: 'order', type: 'belongs_to', destination: 'shop::Order', through: null, on: 'order_id = id', public: true, labels: {}, description: null },
      ],
    }),
  ],
  actions: [
    action('shop::Product', 'search', 'read', [...web('GET', '/api/products/actions/search', ['query', 'searchProducts'], 'products_search'), rust('Catalog::search_products')], [
      stage('first', said('before_all', {}, 'Before anything else'), [
        step('limit', spoken(['{who}마다 {time}에 {count}번까지', '{who}ごとに{time}で{count}回まで', 'At most {count} times in {time} for each {who}', '每個{who}在{time}內最多 {count} 次', '每个{who}在{time}内最多 {count} 次'], { count: '60', time: minutes(1), who: spoken(['주소', 'アドレス', 'address', '位址', '地址']) }), {
          origin: 'extension',
          failure: { status: 429, code: 'too_many_requests', message: 'too many requests, try again later' },
        }),
      ]),
      stage('input', 'Check the input', [step('cast', 'Cast text to string', { failure: invalid(null), origin: 'framework' })]),
      stage('logic', 'Build the query', [
        step('filter', 'Only records that match', { detail: 'contains(name, ^arg(:text))' }),
        step('preparation', 'Sort by name', { options: [{ name: 'sort', value: 'name: :asc' }] }),
      ]),
      stage('run', 'Read', [
        step('cache', spoken(['{time} 동안 캐시 사용', '{time}間キャッシュを使用', 'Use the cache for {time}', '使用快取 {time}', '使用缓存 {time}'], { time: minutes(5) }), {
          origin: 'extension',
          detail: 'search(text), actor.id',
          notes: [spoken(['상품이 바뀌면 지워집니다', '商品が変わると削除されます', 'It is removed when a product changes', '商品變更時會清除', '商品变更时会清除'])],
          cases: [
            { when: spoken(['캐시에 있으면', 'キャッシュにあるとき', 'when it is there', '快取裡有時', '缓存里有时']), then: spoken(['저장된 결과를 바로 돌려줌', '保存した結果をすぐに返す', 'Give it back without reading anything', '直接回傳已儲存的結果', '直接返回已保存的结果']) },
            { when: spoken(['없으면', 'ないとき', 'when it is not', '沒有時', '没有时']), then: spoken(['데이터를 읽고 결과를 저장', 'データを読み込み、結果を保存', 'Read the data, and keep the result', '讀取資料並儲存結果', '读取数据并保存结果']) },
          ],
          links: [{ kind: 'action', id: 'shop::Product.restock', label: spoken(['캐시를 지움', 'キャッシュを消す', 'clears it', '會清除快取', '会清除缓存']) }],
        }),
        step('read', 'Read a page of products', { origin: 'framework', links: [{ kind: 'resource', id: 'shop::Product', label: 'reads' }] }),
      ]),
      stage('result', 'Answer', [step('return', 'A page of Product', { origin: 'framework' })]),
    ], {
      description: 'Finds products by their name.',
      inputs: [input('text', 'string', { constraints: [characters(1)] })],
      output: { kind: 'page', type: pageOf('Product'), resource: 'shop::Product', status: 200, fields: [] },
    }),
    action('shop::Product', 'restock', 'update', [...web('POST', '/api/products/{key}/actions/restock', ['mutation', 'restockProduct'], 'products_restock')], [
      stage('input', 'Check the input', [step('cast', 'Cast amount to integer', { failure: invalid('must be at least 1'), origin: 'framework' })]),
      stage('logic', 'Decide what changes', [
        step('change', 'Set stock to an expression', { detail: 'stock + ^arg(:amount)', source: { file: 'crates/ash-studio/examples/shop/main.rs', line: 61, code: 'change atomic_update(:stock, expr(stock + ^arg(:amount)))' } }),
      ]),
      stage('authorize', 'Check the policies', [
        step('policy', 'Only staff may do that', { origin: 'resource', failure: forbidden, policy: { bypass: false, checks: [check('authorize_if', 'actor.staff == true')] } }),
      ]),
      stage('run', 'Write', [step('write', 'Update the product', { origin: 'framework', failure: { status: 404, code: 'not_found', message: 'not found' }, links: [{ kind: 'resource', id: 'shop::Product', label: 'updates' }] })], true),
      stage('notify', 'Tell others', [step('publish', 'Tell clients that listen', { origin: 'framework' })]),
      stage('result', 'Answer', [step('return', 'The updated Product', { origin: 'framework' })]),
    ], { inputs: [input('amount', 'integer', { constraints: [atLeast(1)] })] }),
    action('shop::Order', 'read', 'read', [...web('GET', '/api/orders', ['query', 'orders'], 'orders_read'), { protocol: 'realtime', method: 'SSE', target: '/live/events/orders', path: null }], [
      stage('authorize', 'Check the policies', [
        step('policy', 'Admins may do everything', { origin: 'domain', policy: { bypass: true, checks: [check('authorize_if', 'actor.admin == true')] } }),
        step('policy', 'Customers see their own orders', { origin: 'resource', failure: forbidden, policy: { bypass: false, checks: [check('forbid_unless', 'actor is present'), check('authorize_if', 'customer_id == actor.id', true)] } }),
      ]),
      stage('run', 'Read', [step('read', 'Read a page of orders', { origin: 'framework', links: [{ kind: 'resource', id: 'shop::Order', label: 'reads' }] })]),
      stage('result', 'Answer', [step('return', 'A page of Order', { origin: 'framework' })]),
    ], { primary: true, output: { kind: 'page', type: pageOf('Order'), resource: 'shop::Order', status: 200, fields: [] } }),
    action('shop::Order', 'place', 'action', [...web('POST', '/api/orders/actions/place', ['mutation', 'placeOrder'], 'orders_place'), rust('Sales::place_order')], [
      stage('input', 'Check the input', [
        step('cast', 'Cast product_id to uuid', { failure: invalid('is required'), origin: 'framework' }),
        step('cast', 'Cast quantity to integer', { failure: invalid('must be at least 1'), origin: 'framework' }),
      ]),
      stage('logic', 'Check the rules', [
        step('validation', 'quantity must be at most 10', { failure: invalid('at most 10 of one product'), conditions: ['actor.staff is not true'] }),
      ]),
      stage('authorize', 'Check the policies', [
        step('policy', 'Whoever is signed in may order', { origin: 'resource', failure: { status: 401, code: 'unauthenticated', message: null }, policy: { bypass: false, checks: [check('authorize_if', 'actor is present')] } }),
      ]),
      stage('run', 'Run', [
        step('reactor', 'Run the reactor Checkout', { links: [{ kind: 'reactor', id: 'shop::Checkout', label: 'runs' }], description: 'Takes the product out of the stock, charges the customer, and creates the order.' }),
      ]),
      stage('result', 'Answer', [step('return', 'The new Order', { origin: 'framework' })]),
    ], {
      labels: { ko: '주문하기', ja: '注文する', en: 'Place an order', 'zh-TW': '送出訂單', 'zh-CN': '提交订单' },
      description: 'Buys a product. Nothing is left behind when a part of it fails.',
      inputs: [
        input('product_id', 'uuid', { labels: { ko: '상품 ID', ja: '商品 ID', en: 'Product ID', 'zh-TW': '商品 ID', 'zh-CN': '商品 ID' } }),
        input('quantity', 'integer', { required: false, default: '1', constraints: [atLeast(1)], labels: { ko: '수량', ja: '数量', en: 'Quantity' } }),
      ],
      output: {
        kind: 'record',
        type: 'Order',
        resource: 'shop::Order',
        status: 200,
        fields: [
          returned('id', 'uuid', { labels: { ko: 'ID', ja: 'ID', en: 'ID', 'zh-TW': 'ID', 'zh-CN': 'ID' } }),
          returned('address', 'map', { nullable: true, parts: [part('city', 'string', { labels: { en: 'City', 'zh-TW': '城市' } })] }),
          returned('total', 'decimal', { kind: 'calculation', always: false }),
        ],
      },
      typescript: 'export interface OrdersPlaceRequest {\n  product_id: string\n}\n',
      unseen: 1,
    }),
    action('shop::Order', 'ship', 'update', web('POST', '/api/orders/{key}/actions/ship', ['mutation', 'shipOrder'], 'orders_ship'), [
      stage('logic', 'Decide what changes', [
        step('validation', 'status must be :paid', { detail: 'status == :paid', failure: invalid('is not paid yet') }),
        step('change', 'Set status to :shipped', { options: [{ name: 'attribute', value: 'status' }, { name: 'value', value: ':shipped' }] }),
      ]),
      stage('authorize', 'Check the policies', [
        step('policy', 'Only staff may do that', { origin: 'resource', failure: forbidden, policy: { bypass: false, checks: [check('authorize_if', 'actor.staff == true')] } }),
      ]),
      stage('before', 'Before the write', [step('hook', 'Call a function', { source: { file: 'crates/ash-studio/examples/shop/main.rs', line: 96, code: 'change before_action(|changeset, _| {\n    let code = tracking_code();\n    changeset.force_change_attribute("tracking_code", code)\n})' }, logic: [
        node('0', 'read', said('read_some', {}, 'Read records'), 'ash::count(shipments, all())', { links: [{ kind: 'action', id: 'shop::Shipment.read', label: 'calls' }] }),
        node('1', 'condition', said('if', {}, 'If'), 'waiting > 100', {
          branches: [
            { label: null, nodes: [node('1.0/0', 'fail', said('refuse', {}, 'Refuse it'), 'has to wait for the others', { failure: invalid('has to wait for the others') })] },
            { label: said('otherwise', {}, 'otherwise'), nodes: [] },
          ],
        }),
        unseen('2', 'warehouse.tell(&order, print_label)', WHY.warehouse, {
          branches: [
            {
              label: said('given_to', { name: 'tell' }, 'given to tell, which decides whether it runs'),
              nodes: [
                node('2.0/0', 'sql', said('sql_read', { tables: { list: ['shipments'] } }, 'Read from shipments'), null, {
                  note: said('sql_at_runtime', {}, 'Parts of it are only known when it runs'),
                }),
                unseen('2.0/1', 'sqlx::query(&statement)', WHY.statement),
              ],
            },
          ],
        }),
      ] })], true),
      stage('run', 'Write', [step('write', 'Update the order', { origin: 'framework', failure: { status: 404, code: 'not_found', message: 'not found' }, links: [{ kind: 'resource', id: 'shop::Order', label: 'updates' }] })], true),
      stage('after', 'After the write', [step('signal', 'Emit order_shipped', { links: [{ kind: 'signal', id: 'shop::SalesSignals.order_shipped', label: 'emits' }] })], true),
      stage('notify', 'Tell others', [step('publish', 'Tell clients that listen', { origin: 'framework' })]),
      stage('result', 'Answer', [step('return', 'The updated Order', { origin: 'framework' })]),
    ], { unseen: 2 }),
    action('shop::Order', 'confirm', 'update', [], [
      stage('first', said('before_all', {}, 'Before anything else'), [
        step('identity', spoken(['서명 확인', '署名を確認', 'Check the signature', '驗證簽章', '验证签名']), { origin: 'extension', detail: 'Stripe-Signature', failure: { status: 401, code: 'unauthenticated', message: 'the signature is wrong' } }),
      ]),
      stage('logic', 'Decide what changes', [
        step('state', spoken(['{from} → {to}', '{from} → {to}', '{from} → {to}', '{from} → {to}', '{from} → {to}'], { from: 'placed', to: 'paid' }), { origin: 'extension', failure: { status: 409, code: 'conflict', message: 'it is not placed any more' } }),
        step('lock', spoken(['주문마다 한 번에 하나만 실행', '注文ごとに一度に一つだけ実行', 'Only one at a time for each order', '每筆訂單一次只執行一個', '每个订单一次只执行一个']), { origin: 'extension', failure: { status: 503, code: 'unavailable', message: null } }),
        step('remote', spoken(['{name}에 결제 확인', '{name} で支払いを確認', 'Ask {name} for the payment', '向 {name} 確認付款', '向 {name} 确认付款'], { name: 'Stripe' }), { origin: 'extension', detail: 'GET /v1/charges/{id}' }),
        step('switch', spoken(['새 결제 방식을 켠 고객만', '新しい決済を有効にした顧客のみ', 'Only for customers with the new checkout', '僅限已啟用新結帳流程的客戶', '仅限已启用新结账流程的客户']), { origin: 'extension', detail: 'new_checkout' }),
      ]),
      stage('run', 'Write', [step('write', 'Update the order', { origin: 'framework', links: [{ kind: 'resource', id: 'shop::Order', label: 'updates' }] })], true),
      stage('after', 'After the write', [
        step('history', spoken(['변경 내용을 기록', '変更を記録', 'Keep what has changed', '記錄變更內容', '记录变更内容']), { origin: 'extension' }),
        step('search', spoken(['검색 색인 갱신', '検索インデックスを更新', 'Update the search index', '更新搜尋索引', '更新搜索索引']), { origin: 'extension' }),
      ], true),
      stage('after', said('once_worked', {}, 'Once it has worked'), [
        step('job', spoken(['{action} 액션을 나중에 실행', '{action} をあとで実行', 'Run {action} later', '稍後執行 {action}', '稍后执行 {action}'], { action: 'Shipment.prepare' }), {
          origin: 'extension',
          notes: [spoken(['실패하면 {count}번까지 다시 시도합니다', '失敗すると{count}回まで再試行します', 'It is tried up to {count} times', '失敗時最多重試 {count} 次', '失败时最多重试 {count} 次'], { count: '5' })],
          links: [{ kind: 'action', id: 'shop::Shipment.prepare', label: spoken(['나중에 실행', 'あとで実行', 'runs later', '稍後執行', '稍后执行']) }],
        }),
        step('mail', spoken(['{to}에게 메일 보내기', '{to} にメールを送信', 'Send a mail to {to}', '寄信給 {to}', '发邮件给 {to}'], { to: 'customer.email' }), { origin: 'extension', detail: 'ReceiptMail' }),
        step('file', spoken(['영수증 PDF 저장', '領収書の PDF を保存', 'Keep the receipt as a PDF', '儲存收據 PDF', '保存收据 PDF']), { origin: 'extension' }),
        step('other', spoken(['5초 기다림', '5 秒待つ', 'Wait for 5 seconds', '等待 5 秒', '等待 5 秒']), { origin: 'extension' }),
      ], false, said('once_worked_why', {}, 'After the transaction, when nothing can be undone any more.')),
      stage('result', 'Answer', [step('return', 'The updated Order', { origin: 'framework' })]),
    ], {
      labels: { ko: '결제 확인', ja: '支払いの確認', en: 'Confirm the payment', 'zh-TW': '確認付款', 'zh-CN': '确认付款' },
      triggers: [
        trigger('webhook', 'stripe', spoken(['{name}에서 결제 완료를 알릴 때', '{name} が支払い完了を知らせたとき', 'When {name} says that it was paid', '{name} 通知付款完成時', '{name} 通知付款完成时'], { name: 'Stripe' }), { code: 'POST /hooks/stripe' }),
      ],
    }),
    action('shop::Order', 'cancel_forgotten', 'update', [], [
      stage('logic', 'Decide what changes', [
        step('state', spoken(['{from} → {to}', '{from} → {to}', '{from} → {to}', '{from} → {to}', '{from} → {to}'], { from: 'placed, paid', to: 'cancelled' }), { origin: 'extension' }),
      ]),
      stage('run', 'Write', [step('write', 'Update the order', { origin: 'framework', links: [{ kind: 'resource', id: 'shop::Order', label: 'updates' }] })], true),
      stage('result', 'Answer', [step('return', 'The updated Order', { origin: 'framework' })]),
    ], {
      labels: { ko: '잊힌 주문 취소', ja: '放置された注文を取り消す', en: 'Cancel forgotten orders', 'zh-TW': '取消逾期訂單', 'zh-CN': '取消逾期订单' },
      triggers: [
        trigger('schedule', 'every_night', spoken(['매일 {time}', '毎日 {time}', 'Every day at {time}', '每天 {time}', '每天 {time}'], { time: '03:00' }), { code: '0 3 * * *', timezone: 'Asia/Seoul' }),
        trigger('condition', 'unpaid', spoken(['{count}분마다', '{count}分ごと', 'Every {count} minutes', '每 {count} 分鐘', '每 {count} 分钟'], { count: '10' }), {
          code: '*/10 * * * *',
          condition: 'status == :placed and inserted_at < ago(1, :day)',
          notes: [spoken(['실패하면 {count}번까지 다시 시도합니다', '失敗すると{count}回まで再試行します', 'It is tried up to {count} times', '失敗時最多重試 {count} 次', '失败时最多重试 {count} 次'], { count: '5' })],
        }),
      ],
    }),
    action('shop::Payment', 'charge', 'create', [rust('Sales::charge')], [
      stage('run', 'Write', [step('write', 'Create the payment', { origin: 'framework', links: [{ kind: 'resource', id: 'shop::Payment', label: 'creates' }] })], true),
      stage('result', 'Answer', [step('return', 'The new Payment', { origin: 'framework' })]),
    ]),
    action('shop::Shipment', 'prepare', 'create', [], [
      stage('run', 'Write', [step('write', 'Create the shipment', { origin: 'framework', links: [{ kind: 'resource', id: 'shop::Shipment', label: 'creates' }] })], true),
      stage('result', 'Answer', [step('return', 'The new Shipment', { origin: 'framework' })]),
    ], { inputs: [input('order_id', 'uuid', { from: 'attribute' })] }),
    action('shop::Shipment', 'read', 'read', web('GET', '/api/shipments', ['query', 'shipments'], 'shipments_read'), [
      stage('run', 'Read', [step('read', 'Read a page of shipments', { origin: 'framework', links: [{ kind: 'resource', id: 'shop::Shipment', label: 'reads' }] })]),
      stage('result', 'Answer', [step('return', 'A page of Shipment', { origin: 'framework' })]),
    ], { primary: true, output: { kind: 'page', type: pageOf('Shipment'), resource: 'shop::Shipment', status: 200, fields: [] } }),
  ],
  reactors: [
    {
      id: 'shop::Checkout',
      name: 'Checkout',
      description: 'Takes the product out of the stock, charges the customer, and creates the order.',
      inputs: [
        { name: 'product_id', default: null, description: null },
        { name: 'quantity', default: '1', description: null },
      ],
      returns: 'shop::Checkout/order',
      steps: [
        reactorStep('product', 'get', 'Get Product', { arguments: [{ name: 'id', from: 'input', text: 'product_id' }] }),
        reactorStep('taken', 'update', 'Update Product with take', { after: after('product'), undo: true, arguments: [{ name: 'initial', from: 'step', text: 'product' }, { name: 'quantity', from: 'input', text: 'quantity' }] }),
        reactorStep('price', 'step', 'Call a function', { after: after('product'), arguments: [{ name: 'price', from: 'step', text: 'product.price' }], source: { file: 'crates/ash-studio/examples/shop/main.rs', line: 130, code: 'run |arguments| Ok(pricing.price_of(&product))' }, logic: [unseen('0', 'pricing.price_of(&product)', WHY.price, { id: 'shop::Checkout/price/0' })] }),
        reactorStep('payment', 'create', 'Create Payment with charge', { after: after('price', 'taken'), max_retries: 2, undo: true, compensate: true, arguments: [{ name: 'amount', from: 'step', text: 'price' }], links: [{ kind: 'action', id: 'shop::Payment.charge', label: 'calls' }] }),
        reactorStep('notes', 'switch', 'Choose by gift', {
          after: after('payment'),
          branches: [
            { label: 'is a gift', steps: [reactorStep('notes/wrap', 'step', 'Call a function')] },
            { label: 'otherwise', steps: [] },
          ],
        }),
        reactorStep('order', 'create', 'Create Order', { after: after('payment', 'taken'), arguments: [{ name: 'product_id', from: 'step', text: 'taken.id' }, { name: 'payment_id', from: 'step', text: 'payment.id' }] }),
      ],
    },
  ],
  signals: [
    {
      id: 'shop::SalesSignals.order_shipped',
      name: 'order_shipped',
      group: 'SalesSignals',
      phase: 'after_action',
      description: 'An order has left the house.',
      arguments: [{ name: 'order_id', type: 'uuid', required: true }],
      emitted_by: ['shop::Order.ship'],
      heard_by: [{ listener: 'prepare', action: 'shop::Shipment.prepare' }],
    },
  ],
}

/** What `runs.json` would say, at any time. */
export function report(): Report {
  const at = (minutes: number) => new Date(Date.now() + minutes * 60_000).toISOString()
  const run = (action: string, trigger: string | null, more: Partial<Run>): Run => ({
    action,
    trigger,
    next: null,
    last: null,
    worked: null,
    error: null,
    waiting: 0,
    running: 0,
    failed: 0,
    ...more,
  })
  return {
    queue: 'works',
    runs: [
      run('shop::Order.cancel_forgotten', 'every_night', { next: at(431), last: at(-1009), worked: true }),
      run('shop::Order.cancel_forgotten', 'unpaid', { next: at(4), last: at(-6), worked: false, error: 'the database did not answer within 5 seconds', waiting: 12, running: 2, failed: 3 }),
      run('shop::Shipment.prepare', null, { last: at(-1), worked: true, waiting: 1 }),
    ],
  }
}
