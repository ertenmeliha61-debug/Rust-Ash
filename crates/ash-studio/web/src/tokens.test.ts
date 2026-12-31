import { readFileSync } from 'node:fs'
import { expect, test } from 'vitest'

const css = readFileSync('src/tokens.css', 'utf8')
const tokensOf = (selector: string) => {
  const block = css.slice(css.indexOf(`${selector} {`), css.indexOf('\n}', css.indexOf(`${selector} {`)))
  return Object.fromEntries([...block.matchAll(/--([\w-]+): (#[0-9a-f]{6});/g)].map(([, name, color]) => [name!, color!]))
}
/** How bright a colour is for people, as WCAG has it. */
const brightness = (color: string) => {
  const [red, green, blue] = [1, 3, 5].map((at) => {
    const value = parseInt(color.slice(at, at + 2), 16) / 255
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * red! + 0.7152 * green! + 0.0722 * blue!
}
const contrast = (one: string, other: string) => {
  const [dark, light] = [brightness(one), brightness(other)].sort((a, b) => a - b)
  return (light! + 0.05) / (dark! + 0.05)
}

test.each(['.ash-studio[data-theme]', ".ash-studio[data-theme='dark']"])('all texts can be read on every ground of %s', (selector) => {
  const tokens = tokensOf(selector)
  const weak = ['ground', 'surface', 'sunken'].flatMap((ground) =>
    Object.entries({ ink: 7, 'ink-2': 7, 'ink-3': 4.5, read: 4.5, destroy: 4.5, update: 4.5 }).flatMap(([text, least]) => {
      const own = contrast(tokens[text]!, tokens[ground]!)
      return own < least ? [`${text} on ${ground}: ${own.toFixed(2)}`] : []
    }),
  )
  for (const [text, ground] of [['destroy', 'destroy-soft'], ['update', 'update-soft'], ['ink-2', 'update-soft']] as const) {
    if (contrast(tokens[text]!, tokens[ground]!) < 4.5) weak.push(`${text} on ${ground}`)
  }
  expect(weak).toEqual([])
})
