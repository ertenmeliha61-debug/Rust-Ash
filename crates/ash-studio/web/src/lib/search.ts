import type { Action, Entry } from '../blueprint.ts'
import { isExposed, type Model } from './model.ts'

export interface Hit {
  action: Action
  /** The entry in which it was found, when the name does not say why it is here. */
  entry: Entry | null
}

/** Actions in which every word is found somewhere. Those with the words in their names, in any language, come first. */
export function search(model: Model, text: string, onlyExposed: boolean): Hit[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean)
  const hits: (Hit & { rank: number })[] = []
  for (const action of model.blueprint.actions) {
    if (onlyExposed && !isExposed(action)) continue
    const name = action.name.toLowerCase()
    const id = action.id.toLowerCase()
    const description = action.description?.toLowerCase() ?? ''
    const labels = Object.values(action.labels).map((label) => label.toLowerCase())
    let entry: Entry | null = null
    let rank = 0
    for (const word of words) {
      if (name.startsWith(word)) continue
      if (name.includes(word) || labels.some((label) => label.includes(word))) rank += 1
      else if (id.includes(word)) rank += 2
      else {
        const found = action.entries.find((entry) => entry.target.toLowerCase().includes(word))
        entry ??= found ?? null
        rank += found ? 3 : description.includes(word) ? 4 : Infinity
      }
    }
    if (rank < Infinity) hits.push({ action, entry, rank })
  }
  return hits.sort((a, b) => a.rank - b.rank)
}
