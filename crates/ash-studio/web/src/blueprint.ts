/**
 * What `blueprint.json` says about a backend. `crates/ash-studio/src/blueprint.rs` writes it, and this page only
 * shows it: nothing about the order or meaning of the logic is decided here.
 *
 * All ids are unique in the whole document. Lists that can be empty are always there, and what is not known is `null`.
 */
export interface Blueprint {
  format: 1
  app: {
    name: string
    version: string | null
    /** Changes whenever anything else in the document does. */
    revision: string
  }
  domains: Domain[]
  resources: Resource[]
  /** Every action. Those with an entry that is not `rust` are what clients can call. */
  actions: Action[]
  reactors: Reactor[]
  signals: Signal[]
  /** Mistakes in the definitions. The backend starts with them, but what they are about fails when it is called. */
  problems: Problem[]
}

/**
 * What a developer has written, a sentence of the studio itself, or one of an extension. The page has those of the studio
 * in several languages, extensions bring their own, and the others are shown as they are.
 */
export type Text = string | Sentence | Spoken
export interface Sentence {
  /** Which one it is: a key of `i18n/phrases.json`. */
  phrase: string
  /** In English, with everything filled in. */
  text: string
  /** What belongs in the places of the phrase. A `string` in here is a name or code. */
  values: Record<string, Filling>
}
/** What an extension says about itself, see `ash::describe::Said`. */
export interface Spoken {
  /** By language, with `{names}` for the values. */
  texts: Labels
  /** In English, with everything filled in. */
  text: string
  values: Record<string, Filling>
}
/** Several texts are joined with `and`, with `or`, or only follow each other. */
export type Filling = Text | { all: Text[] } | { any: Text[] } | { list: Text[] }

/** What something is called, by language: `{ ko: '가격', 'zh-TW': '售價' }`. Languages without a name are left out. */
export type Labels = Record<string, string>

export interface Problem {
  /** A mistake in a definition, or logic that the studio could not follow. */
  kind: 'mistake' | 'unseen'
  /** The id of the resource, or `null` when it is about a domain. */
  resource: string | null
  /** The name of the action or field of the resource whose logic it is about. */
  member: string | null
  message: Text
  source: Source | null
}

export interface Domain {
  id: string
  name: string
  labels: Labels
  description: string | null
  /** Ids of resources. */
  resources: string[]
}

export interface Resource {
  id: string
  /** Short, such as `Order`. */
  name: string
  /** What clients call it, such as `orders`. `null` when they can not use it. */
  api_name: string | null
  domain: string | null
  labels: Labels
  description: string | null
  /** Such as `Ets` or `Postgres`. */
  data_layer: string
  source: Source | null
  fields: Field[]
  relationships: Relationship[]
  /** The states of its fields, for an extension that has them. */
  states: StateMachine[]
  /** What extensions do for the whole resource. */
  notes: Text[]
}

export interface StateMachine {
  /** The attribute that has the state. */
  field: string
  states: { name: string; labels: Labels; initial: boolean }[]
  transitions: Transition[]
}
export interface Transition {
  /** The id of an action. */
  action: string
  /** The names of states. Empty when it can be any, or when the record is new. */
  from: string[]
  to: string[]
}

export interface Field {
  name: string
  kind: 'attribute' | 'calculation' | 'aggregate'
  /** For people, such as `string`, `OrderStatus` or `list of string`. */
  type: Text
  public: boolean
  primary_key: boolean
  /** Whether the value can be missing. */
  optional: boolean
  sensitive: boolean
  default: string | null
  /** Such as `at least 3 characters`, or `one of` the values of an enum. */
  constraints: Text[]
  /** How a calculation or aggregate gets its value. */
  expression: string | null
  /** What its function does, for a calculation that has one. */
  logic: LogicNode[]
  /** In how many places that could not be followed. */
  unseen: number
  labels: Labels
  description: string | null
}

export interface Relationship {
  name: string
  type: 'belongs_to' | 'has_one' | 'has_many' | 'many_to_many'
  /** The id of a resource. */
  destination: string
  /** The id of the resource in between, for `many_to_many`. */
  through: string | null
  /** Such as `customer_id = id`. `null` when it is not made of attributes. */
  on: string | null
  public: boolean
  labels: Labels
  description: string | null
}

export type ActionType = 'create' | 'read' | 'update' | 'destroy' | 'action'

export interface Action {
  /** Such as `shop::Order.place`. */
  id: string
  /** The id of its resource. */
  resource: string
  name: string
  type: ActionType
  /** Whether it is the one that is used for its type when nothing else is said. */
  primary: boolean
  labels: Labels
  description: string | null
  source: Source | null
  /** How it can be called. */
  entries: Entry[]
  /** How it starts when nobody calls it. */
  triggers: Trigger[]
  inputs: Input[]
  /** What clients can say in the query of REST about the answer they want. */
  parameters: Parameter[]
  output: Output
  /** The types of what clients send and get, with the names of all fields. `null` when they can not call it. */
  typescript: string | null
  /** What happens, in the order in which it happens. */
  stages: Stage[]
  /** In how many places its logic, also that of its reactors, could not be followed. What is shown is complete when it is 0. */
  unseen: number
}

export type Parameter = 'fields' | 'limit' | 'offset' | 'after' | 'before' | 'count' | 'sort' | 'filter'

export interface Entry {
  protocol: 'rest' | 'graphql' | 'mcp' | 'realtime' | 'files' | 'admin' | 'rust'
  /** `GET`, `query`, `mutation`, `tool`, `SSE`, `WS`, `fn` and so on. */
  method: string
  /** `/api/orders/{key}`, `placeOrder`, `orders_place`, `Shop::place_order`. */
  target: string
  /** Where the protocol is served, when the target does not say it: `/graphql`. */
  path: string | null
}

export interface Trigger {
  /** At certain times, for each record that a condition is true for, or when another system sends something. */
  kind: 'schedule' | 'condition' | 'webhook'
  /** Unique for the action. */
  name: string
  /** `Every day at 03:00`. */
  title: Text
  /** `0 3 * * *`, or the path of a webhook. */
  code: string | null
  /** `Asia/Seoul` */
  timezone: string | null
  /** Which records it is for. */
  condition: string | null
  notes: Text[]
}

export interface Input {
  name: string
  type: Text
  /** An attribute of the resource that is written as it is, or an argument for the logic. */
  from: 'attribute' | 'argument'
  required: boolean
  sensitive: boolean
  default: string | null
  constraints: Text[]
  labels: Labels
  description: string | null
  /** What is in a map or struct, or in each item of a list of them. */
  parts: Part[]
}
export interface Part {
  name: string
  type: Text
  required: boolean
  constraints: Text[]
  labels: Labels
  description: string | null
  parts: Part[]
}

export interface Output {
  kind: 'record' | 'page' | 'value' | 'nothing'
  /** For people, such as `Order`, `page of Order` or `integer`. */
  type: Text
  /** The id of the resource whose record it is. */
  resource: string | null
  /** With which REST answers. 204 has no body. `null` when clients can not call it. */
  status: number | null
  /** What is in the record, in each record of the page, or in the value. */
  fields: Returned[]
}
export interface Returned {
  name: string
  kind: 'attribute' | 'calculation' | 'aggregate' | 'relationship'
  type: Text
  /** Whether it can be `null`. */
  nullable: boolean
  /** Whether it is there without being asked for. */
  always: boolean
  labels: Labels
  description: string | null
  parts: Part[]
}

export type StageKind =
  /** What extensions do before anything else, such as to limit the number of calls. */
  | 'first'
  /** Inputs are cast and checked against their types. */
  | 'input'
  /** Changes, validations and preparations, which decide what will be done. */
  | 'logic'
  /** Policies. */
  | 'authorize'
  /** What runs right before the data is touched. */
  | 'before'
  /** The data layer reads or writes, or a generic action runs. */
  | 'run'
  /** What runs right after it. */
  | 'after'
  /** Signals and notifications. */
  | 'notify'
  /** What the caller gets. */
  | 'result'
  /** What the action has written while it was recorded, although nothing in the other stages says so. */
  | 'recorded'

export interface Stage {
  id: string
  kind: StageKind
  /** Such as `Check the input`. */
  title: Text
  /** One sentence about what the stage is for, or `null` when the title says it. */
  summary: Text | null
  steps: Step[]
  /** Whether it is undone together with the write when something fails. Stages in a transaction follow each other. */
  in_transaction: boolean
}

export type StepKind =
  | 'cast'
  | 'validation'
  | 'change'
  | 'preparation'
  | 'filter'
  | 'policy'
  | 'hook'
  | 'read'
  | 'write'
  | 'function'
  | 'reactor'
  | 'signal'
  | 'publish'
  | 'return'
  | FeatureKind

/** What an extension adds to an action. */
export type FeatureKind =
  | 'cache'
  | 'limit'
  | 'lock'
  /** Something that runs later. */
  | 'job'
  | 'mail'
  | 'file'
  /** A call of another system. */
  | 'remote'
  /** Who signs in, and with what. */
  | 'identity'
  | 'history'
  /** Which state follows which. */
  | 'state'
  | 'search'
  /** Something that is only there for some. */
  | 'switch'
  | 'other'

export interface Step {
  id: string
  kind: StepKind
  /** What it does in a few words, such as `Set status to :paid`. */
  title: Text
  /** An expression or value in code that says more, such as `stock - quantity`. */
  detail: string | null
  description: Text | null
  /** More sentences about it, each on its own. */
  notes: Text[]
  /** Where the step was written: in the action itself, or in something that is shared by several actions. */
  origin: 'action' | 'pipeline' | 'resource' | 'domain' | 'extension' | 'framework'
  /** It only runs when all of these hold. */
  conditions: Text[]
  /** What happens in each case, such as when something is in the cache and when it is not. */
  cases: { when: Text; then: Text }[]
  /** What a policy checks. `null` for other steps. */
  policy: Policy | null
  /** How the call ends when the step does not pass. `null` when it can not refuse anything. */
  failure: Failure | null
  options: Option[]
  /** What else takes part: other actions, resources, reactors and signals. */
  links: Link[]
  source: Source | null
  /** What its functions do, as far as the source code says it. Empty when there are none, and in release builds. */
  logic: LogicNode[]
}

/** Something that a function or an SQL statement does. */
export interface LogicNode {
  id: string
  kind: LogicKind
  title: Text
  /** The code that says the rest. */
  code: string | null
  /** One more sentence, such as why something is `unseen`. */
  note: Text | null
  /** How the call ends here. */
  failure: Failure | null
  links: Link[]
  source: Source | null
  /** What happens inside of it, or in each case. */
  branches: { label: Text | null; nodes: LogicNode[] }[]
}
export type LogicKind =
  | 'condition'
  | 'choice'
  | 'loop'
  | 'read'
  | 'write'
  /** A function of the application, or another action. */
  | 'call'
  /** Something that happens later, or one of several functions. */
  | 'hook'
  | 'set'
  | 'compute'
  | 'fail'
  | 'return'
  | 'sql'
  | 'cache'
  | 'limit'
  | 'lock'
  | 'job'
  | 'mail'
  | 'remote'
  /** A part of an SQL statement. */
  | 'clause'
  /** Something that could not be followed, so that nobody takes the rest for everything. The note says why. */
  | 'unseen'

export interface Policy {
  /** A bypass that passes makes the policies after it irrelevant. */
  bypass: boolean
  /** The checks from top to bottom. The first one that decides wins, and without a decision it is forbidden. */
  checks: Check[]
}
export interface Check {
  effect: 'authorize_if' | 'authorize_unless' | 'forbid_if' | 'forbid_unless'
  text: Text
  /** Whether it hides the records that do not match, instead of refusing the call. */
  filters: boolean
}

export interface Failure {
  /** The status in HTTP: 401, 403, 404, 409, 422, 429, 503. */
  status: number
  /** For programs, as clients get it: `invalid`, `required`, `not_found` and so on. Extensions can have their own. */
  code: string
  /** What the caller is told, when that is known. */
  message: string | null
}

export interface Option {
  name: Text
  value: Text
}

export interface Link {
  kind: 'action' | 'resource' | 'reactor' | 'signal'
  id: string
  /** What the step does with it, or what an extension says about that. */
  label: LinkWord | Spoken
}
export type LinkWord =
  | 'creates'
  | 'reads'
  | 'updates'
  | 'destroys'
  | 'returns'
  | 'relates'
  | 'manages'
  | 'calls'
  | 'undoes_with'
  | 'locks'
  | 'emits'
  | 'runs'
  | 'runs_later'

export interface Source {
  file: string
  line: number
  /** The code as it was written. Only known in debug builds. */
  code: string | null
}

export interface Reactor {
  id: string
  name: string
  description: string | null
  inputs: { name: string; default: string | null; description: string | null }[]
  steps: ReactorStep[]
  /** The id of the step whose result it returns. `null` when it returns those of all. */
  returns: string | null
}

export interface ReactorStep {
  id: string
  name: string
  /** `create`, `update`, `get`, `step`, `map`, `switch`, `compose` and so on. */
  kind: string
  /** What it does in a few words, such as `Create Payment`. */
  title: Text
  description: string | null
  /** The ids of the steps next to it that have to be done before. */
  after: string[]
  arguments: ReactorArgument[]
  max_retries: number | null
  /** Whether it is undone when a later step fails. */
  undo: boolean
  /** Whether it handles its own failure. */
  compensate: boolean
  /** Whether it only runs under a condition. */
  conditional: boolean
  links: Link[]
  source: Source | null
  /** See `Step`. */
  logic: LogicNode[]
  /** Steps inside, each branch with its own. Empty for most. */
  branches: { label: Text | null; steps: ReactorStep[] }[]
}
export interface ReactorArgument {
  name: string
  from: 'input' | 'step' | 'element' | 'value'
  /** The name of the input or step, or the value itself. With a path: `order.id`. */
  text: string
}

export interface Signal {
  id: string
  name: string
  /** The module that defines it. */
  group: string
  phase: 'before_action' | 'after_action' | 'after_transaction'
  description: string | null
  arguments: { name: string; type: Text; required: boolean }[]
  /** Ids of actions. */
  emitted_by: string[]
  heard_by: { listener: string; action: string }[]
}
