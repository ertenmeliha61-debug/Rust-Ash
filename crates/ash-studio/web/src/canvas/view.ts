import { createContext, useContext } from 'react'
import { isSame, type Selection, type ViewProps } from '../lib/model.ts'

/** What was given to a view, for everything inside of it. */
export const ViewContext = createContext<ViewProps | null>(null)

export function useView() {
  const view = useContext(ViewContext)
  if (!view) throw new Error('This is only for components on a canvas')
  return view
}

/** The attributes of a button that selects something. The styles know by `aria-pressed` what is selected. */
export function useSelectable(selection: Selection) {
  const { selection: current, onSelect } = useView()
  return { type: 'button' as const, 'aria-pressed': isSame(current, selection), onClick: () => onSelect(selection) }
}
