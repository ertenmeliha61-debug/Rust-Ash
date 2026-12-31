import { expect, test } from 'vitest'
import { dedent, tokensOf } from './highlight.ts'

const marked = (code: string) => tokensOf(code).flatMap(({ kind, text }) => (kind === 'text' ? [] : [`${kind} ${text}`]))

test('atoms are not paths, and lifetimes are not strings', () => {
  expect(marked('change set_attribute(:open?, shop::Order) // :no "no"')).toEqual(['atom :open?', 'comment // :no "no"'])
  expect(marked(`let a: &'a str = r#"x "y" z"#; 'c'`)).toEqual(['keyword let', 'string r#"x "y" z"#', "string 'c'"])
})

test('nothing of the code gets lost', () => {
  const code = 'expr(stock + ^arg(:amount) * 1_000.5) /* "open'
  expect(tokensOf(code).map(({ text }) => text).join('')).toBe(code)
})

test('the indentation of the file is left out', () => {
  expect(dedent('hook(|a| {\n            a.b()\n        })')).toBe('hook(|a| {\n    a.b()\n})')
  expect(dedent('\n    a {\n\n      b\n    }\n')).toBe('a {\n\n  b\n}')
})
