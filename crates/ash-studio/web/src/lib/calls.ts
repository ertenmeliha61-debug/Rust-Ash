import type { Action, Entry, Filling, Input, Part, Resource, Text } from '../blueprint.ts'
import type { Model } from './model.ts'
import { PROTOCOL } from './words.ts'

/** How somebody can call an action from the outside, ready to be copied. */
export interface Example {
  title: string
  code: string
}

const UUID = '7d1f0c52-3c1e-4b8a-9a55-0f2d6c1b7e10'

/** What stands for a value of an enum in GraphQL, which has no quotes. */
class Name {
  constructor(readonly text: string) {}
}

/** What was filled into the first of the texts with one of these phrases. */
function filled(texts: Text[], phrases: string[], place: string): Filling | undefined {
  for (const text of texts) if (typeof text !== 'string' && 'phrase' in text && phrases.includes(text.phrase)) return text.values[place]
  return undefined
}
/** One of the values that are allowed, when there are only some. */
function firstOf(constraints: Text[]): string | undefined {
  const values = filled(constraints, ['one_of'], 'values')
  const first = values && typeof values === 'object' && 'any' in values ? values.any[0] : values
  return typeof first === 'string' ? first.replace(/^:/, '') : undefined
}
/** The smallest number, or the shortest length, that is allowed. */
function leastOf(constraints: Text[]): number {
  const least = filled(constraints, ['at_least', 'more_than'], 'value')
  const number = typeof least === 'object' && 'phrase' in least ? least.values['number'] : least
  const isMore = filled(constraints, ['at_least'], 'value') === undefined && least !== undefined
  return Number.isFinite(Number(number)) ? Number(number) + (isMore ? 1 : 0) : 1
}

/** A value that fits, as JSON. */
function sampleOf(input: Pick<Input, 'type' | 'constraints'> & { default?: string | null; parts?: Part[] }): unknown {
  const { type, constraints, default: preset, parts = [] } = input
  const inner = filled([type], ['list_of'], 'type') as Text | undefined
  if (inner) {
    const each = constraints.flatMap((constraint) => (filled([constraint], ['each'], 'constraint') as Text | undefined) ?? [])
    return [sampleOf({ type: inner, constraints: each, parts })]
  }
  if (parts.length) return Object.fromEntries(parts.filter((part) => part.required).map((part) => [part.name, sampleOf(part)]))
  const value = firstOf(constraints)
  if (value) return type === 'string' ? value : new Name(value)
  const least = leastOf(constraints)
  switch (type) {
    case 'uuid':
      return UUID
    case 'integer':
    case 'float':
      return preset && Number.isFinite(Number(preset)) ? Number(preset) : least
    case 'decimal':
      return `${least}.00`
    case 'boolean':
      return preset !== 'true'
    case 'date':
      return '2026-01-31'
    case 'time':
    case 'time_usec':
      return '12:30:00'
    case 'naive_datetime':
      return '2026-01-31T12:30:00'
    case 'datetime':
    case 'utc_datetime':
    case 'utc_datetime_usec':
      return '2026-01-31T12:30:00Z'
    case 'map':
      return {}
    case 'file':
      return new File([], 'photo.png')
    default:
      return 'example'.padEnd(least, ' text')
  }
}

/** What a call can not do without, and what shows its usual value. */
function samplesOf(inputs: Input[]): [string, unknown][] {
  const useful = inputs.filter((input) => input.required || input.default)
  return (useful.length ? useful : inputs.slice(0, 1)).map((input) => [input.name, sampleOf(input)])
}

const json = (value: unknown, indent = 0) =>
  JSON.stringify(value, (_, value) => (value instanceof Name ? value.text : value), indent)

/** A value in a URL. */
function textOf(value: unknown): string {
  if (value instanceof Name) return value.text
  return typeof value === 'object' ? json(value) : String(value)
}

/** `is_open?` becomes `isOpen`. */
const camel = (name: string) =>
  name
    .split(/[^a-zA-Z0-9]+/)
    .filter(Boolean)
    .map((word, at) => (at ? word[0]!.toUpperCase() : word[0]!.toLowerCase()) + word.slice(1))
    .join('')

const screaming = (name: string) =>
  name
    .replace(/([a-z0-9])([A-Z])/g, '$1_$2')
    .replace(/[^a-zA-Z0-9]+/g, '_')
    .toUpperCase()

const keyOf = (resource: Resource | undefined) => resource?.fields.filter((field) => field.primary_key) ?? []

/** The parameters of the API itself. An argument with such a name needs a prefix. */
const RESERVED = ['filter', 'sort', 'limit', 'offset', 'after', 'before', 'count', 'fields']
/** What an input is called in a query. */
export const parameterName = (input: string) => (RESERVED.includes(input) ? `input.${input}` : input)

function addressOf(entry: Entry, resource: Resource | undefined): string {
  const key = keyOf(resource).map((field) => encodeURIComponent(textOf(sampleOf(field))))
  return location.origin + entry.target.replace('{key}', key.join(','))
}
/** A form, in which a file has the name of a local one after an `@`. */
function form(entry: Entry, action: Action, resource: Resource | undefined): string {
  const parts = samplesOf(action.inputs).flatMap(([name, value]) => {
    const all = Array.isArray(value) ? value : [value]
    return all.map((one) => `${name}=${one instanceof File ? `@${one.name}` : textOf(one)}`)
  })
  return `curl '${addressOf(entry, resource)}'${parts.map((part) => ` \\\n  -F '${part.replaceAll("'", "'\\''")}'`).join('')}`
}
function curl(entry: Entry, action: Action, resource: Resource | undefined): string {
  const url = addressOf(entry, resource)
  const samples = samplesOf(action.inputs)
  if (entry.method === 'GET' || entry.method === 'DELETE') {
    const method = entry.method === 'GET' ? '' : '-X DELETE '
    const query = samples.map(([name, value]) => `${encodeURIComponent(parameterName(name))}=${encodeURIComponent(textOf(value))}`)
    return `curl ${method}'${url}${query.length ? `?${query.join('&')}` : ''}'`
  }
  if (!samples.length) return `curl -X ${entry.method} '${url}'`
  const method = entry.method === 'POST' ? '' : `-X ${entry.method} `
  const body = json(Object.fromEntries(samples), 2).replaceAll("'", "'\\''")
  return `curl ${method}'${url}' \\\n  --json '${body.replaceAll('\n', '\n  ')}'`
}

function literal(value: unknown): string {
  if (value instanceof Name) return screaming(value.text)
  if (Array.isArray(value)) return `[${value.map(literal).join(', ')}]`
  if (value && typeof value === 'object') return `{${Object.entries(value).map(([name, value]) => `${camel(name)}: ${literal(value)}`).join(', ')}}`
  return JSON.stringify(value)
}

function graphql(entry: Entry, action: Action, model: Model): string {
  const resource = model.resources.get(action.resource)
  const returned = action.output.resource ? model.resources.get(action.output.resource) : undefined
  // The primary read has a second field for a single record, which is not called like the list.
  const single =
    action.primary && action.output.kind === 'page' && entry.target !== camel(resource?.api_name ?? entry.target)
  const needsKey = single || action.type === 'update' || action.type === 'destroy'
  const args = needsKey ? keyOf(resource).map((field) => `${camel(field.name)}: ${literal(sampleOf(field))}`) : []
  const inputs = samplesOf(action.inputs).map(([name, value]) => `${camel(name)}: ${literal(value)}`)
  if (action.type === 'read') args.push(...inputs)
  else if (inputs.length) args.push(`input: {\n    ${inputs.join('\n    ')}\n  }`)

  const visible = returned?.fields.filter((field) => field.kind === 'attribute' && field.public && !field.sensitive) ?? []
  const fields = action.type === 'destroy' ? keyOf(returned) : visible.slice(0, 4)
  const names = fields.map((field) => camel(field.name)).join(' ')
  const selected = action.output.kind === 'page' && !single ? `\n    records { ${names} }\n    more\n  ` : `\n    ${names}\n  `
  const call = `${entry.target}${args.length ? `(${args.join(', ')})` : ''}${names ? ` {${selected}}` : ''}`
  return `${entry.method} {\n  ${call}\n}`
}

export function examplesOf(action: Action, model: Model): Example[] {
  const resource = model.resources.get(action.resource)
  return action.entries.flatMap((entry): Example[] => {
    if (entry.protocol === 'rest') return [{ title: 'REST', code: curl(entry, action, resource) }]
    if (entry.protocol === 'files') return [{ title: PROTOCOL.files, code: form(entry, action, resource) }]
    if (entry.protocol === 'graphql' && entry.method !== 'subscription') {
      return [{ title: 'GraphQL', code: graphql(entry, action, model) }]
    }
    return []
  })
}
