import type { Filling, Text } from '../blueprint.ts'
import type { Language, PhraseKey } from './en.ts'

/** Words, or something that stands between them as it is, such as a name in the code. */
export type Piece<T> = string | { it: T }
/** What can be filled into a text of the page: a number, a text of the document, or anything else as `it`. */
export type Value<T> = number | Filling | { it: T }

const PLACE = /\{(\w+)\}/g
const CJK = '[\\u3000-\\u9fff\\uf900-\\ufaff\\uff00-\\uffef]'
const NEEDLESS_SPACE = new RegExp(`(?<=${CJK}) (?=${CJK})`, 'g')

/** Words next to each other become one. Chinese and Japanese only have spaces next to what is in another script. */
function tidy<T>(pieces: Piece<T>[]): Piece<T>[] {
  const joined: Piece<T>[] = []
  for (const piece of pieces) {
    const last = joined.at(-1)
    if (typeof piece === 'string' && typeof last === 'string') joined[joined.length - 1] = last + piece
    else if (piece !== '') joined.push(piece)
  }
  return joined.map((piece) => (typeof piece === 'string' ? piece.replace(NEEDLESS_SPACE, '') : piece))
}

export function fill<T>(language: Language, template: string, values: Record<string, Value<T>>): Piece<T | string>[] {
  const pieces: Piece<T | string>[] = []
  let end = 0
  for (const match of template.matchAll(PLACE)) {
    pieces.push(template.slice(end, match.index))
    const value = values[match[1]!]
    if (value !== undefined) pieces.push(...piecesOf(language, value))
    end = match.index + match[0].length
  }
  return tidy([...pieces, template.slice(end)])
}

function piecesOf<T>(language: Language, value: Value<T>): Piece<T | string>[] {
  if (typeof value === 'number') return [String(value)]
  // Only names and code are filled in.
  if (typeof value === 'string') return [{ it: value }]
  if ('it' in value) return [value]
  if ('phrase' in value || 'texts' in value) return sentence(language, value)
  const [texts, between, last] =
    'all' in value ? [value.all, ...language.all] : 'any' in value ? [value.any, ...language.any] : [value.list, language.list, language.list]
  return texts.flatMap((text, at) => {
    const own = piecesOf<T>(language, text)
    return at === 0 ? own : [at === texts.length - 1 ? last! : between!, ...own]
  })
}

/** A text of the document. What the page does not know is shown in English. */
export function sentence(language: Language, text: Text): Piece<string>[] {
  if (typeof text === 'string') return [text]
  if ('texts' in text) {
    const template = text.texts[language.id] ?? text.texts['en']
    return template === undefined ? [text.text] : fill<string>(language, template, withNumbers(text.values))
  }
  const template = language.phrases[text.phrase as PhraseKey]
  return template === undefined ? [text.text] : fill<string>(language, template, text.values)
}

/** `60` and `03:00` belong to a sentence like its words. Everything else that is filled in looks like code. */
const withNumbers = (values: Record<string, Filling>): Record<string, Filling> =>
  Object.fromEntries(
    Object.entries(values).map(([name, value]) => [name, typeof value === 'string' && /^[\d:.,]+$/.test(value) ? { texts: {}, text: value, values: {} } : value]),
  )
