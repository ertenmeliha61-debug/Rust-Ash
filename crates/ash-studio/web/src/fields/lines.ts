import type { Action, Entry, Field, Input, Labels, Part, Resource, Returned, Text } from '../blueprint.ts'
import { LANGUAGE_NAMES, type LanguageId, type Words } from '../i18n/index.tsx'
import { parameterName } from '../lib/calls.ts'

export const LANGUAGE_IDS = Object.keys(LANGUAGE_NAMES) as LanguageId[]

/** A field in a table. Those that are inside of another one come right after it. */
export interface Line {
  /** Unique in its table. */
  path: string
  name: string
  type: Text
  facts: string[]
  labels: Labels
  description: string | null
  depth: number
}

/** That there is something inside, which has lines of its own. */
const isAboutParts = (constraint: Text): boolean => {
  if (typeof constraint === 'string' || !('phrase' in constraint)) return false
  return constraint.phrase === 'with_parts' || (constraint.phrase === 'each' && isAboutParts(constraint.values['constraint'] as Text))
}
const isChoice = (constraint: Text) => typeof constraint !== 'string' && 'phrase' in constraint && constraint.phrase === 'one_of'

type Facts = (string | false | null)[]
const known = (facts: Facts) => facts.filter((fact) => typeof fact === 'string')

function withParts(line: Line, parts: Part[], factsOf: (part: Part) => Facts): Line[] {
  const inside = parts.flatMap((part) => {
    const { name, type, labels, description } = part
    const own = { path: `${line.path}.${name}`, name, type, facts: known(factsOf(part)), labels, description, depth: line.depth + 1 }
    return withParts(own, part.parts, factsOf)
  })
  return [line, ...inside]
}

/** The action itself, as something that people have a name for as well. */
export const lineOfAction = ({ name, type, labels }: Action, { t }: Words): Line => ({
  path: name,
  name,
  type: t(`type.${type}`),
  facts: [],
  labels,
  description: null,
  depth: 0,
})

export function linesOfInput(input: Input, words: Words, isInQuery: boolean): Line[] {
  const { t, say } = words
  const name = isInQuery ? parameterName(input.name) : input.name
  const { type, labels, description } = input
  const facts = known(inputFacts({ ...input, constraints: input.constraints.filter((constraint) => !isAboutParts(constraint)) }, words))
  return withParts({ path: name, name, type, facts, labels, description, depth: 0 }, input.parts, (part) => [
    t(part.required ? 'required' : 'optional'),
    ...part.constraints.filter((constraint) => !isAboutParts(constraint)).map(say),
  ])
}

export const inputFacts = ({ required, default: preset, constraints, sensitive }: Input, { t, say }: Words): Facts => [
  required ? t('required') : !preset && t('optional'),
  preset && t('by_default', { value: preset }),
  ...constraints.map(say),
  sensitive && t('sensitive'),
]

/** Of what is known about a field, only the values that it can have help those who read it. */
export function linesOfReturned(returned: Returned, { t, say }: Words, resource: Resource | undefined): Line[] {
  const { name, kind, type, nullable, labels, description, parts } = returned
  const choices = resource?.fields.find((field) => field.name === name)?.constraints.filter(isChoice) ?? []
  const facts = known([nullable && t('can_be_null'), kind !== 'attribute' && t(kind), ...choices.map(say)])
  return withParts({ path: name, name, type, facts, labels, description, depth: 0 }, parts, (part) => [
    !part.required && t('can_be_null'),
    ...part.constraints.filter(isChoice).map(say),
  ])
}

/** The fields that say which record it is, when they are in the address. */
export function linesOfKey(resource: Resource | undefined, { t }: Words): Line[] {
  const keys = resource?.fields.filter((field) => field.primary_key) ?? []
  return keys.map(({ name, type, labels, description }: Field) => ({
    path: `{key}.${name}`,
    name,
    type,
    facts: [t('required'), t('in_address')],
    labels,
    description,
    depth: 0,
  }))
}

export interface Request {
  /** How REST calls it, or the form for an action with files. */
  entry: Entry | undefined
  /** The address of a single record of a list. */
  single: Entry | undefined
  isInQuery: boolean
  hasKey: boolean
}
export function requestOf(action: Action): Request {
  const entries = ['rest', 'files'].flatMap((protocol) => action.entries.filter((entry) => entry.protocol === protocol))
  const hasKey = (entry: Entry | undefined) => entry?.target.includes('{key}') ?? false
  const isPage = action.output.kind === 'page'
  const entry = (isPage && entries.find((entry) => !hasKey(entry))) || entries[0]
  return {
    entry,
    single: isPage && !hasKey(entry) ? entries.find(hasKey) : undefined,
    isInQuery: entry?.method === 'GET' || entry?.method === 'DELETE',
    hasKey: hasKey(entry),
  }
}

/** What stands behind a field in the code of a client, whatever language that is in. */
export function commentOf({ name, labels }: Pick<Line, 'name' | 'labels'>): string {
  const names = LANGUAGE_IDS.flatMap((id) => (labels[id] ? [`${id}: ${labels[id]}`] : []))
  return names.length ? `${name} // ${names.join(' · ')}` : name
}

/** The fields that somebody still has to name, as they are called in the table. */
export const unnamed = (lines: Line[]) => [
  ...new Set(lines.filter(({ labels }) => LANGUAGE_IDS.some((id) => !labels[id])).map(({ path }) => path.replace('{key}.', ''))),
]
