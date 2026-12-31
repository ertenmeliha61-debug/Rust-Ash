import { createContext, useContext, type ComponentProps, type MouseEvent, type ReactNode } from 'react'
import type { Action, Resource } from '../blueprint.ts'
import type { Route } from './model.ts'
import { hashOf, navigate } from './route.ts'

/** What the views know about the page that they are in. */
export interface Page {
  /** The address of the folder with `blueprint.json` and `types.ts`, with a `/` at the end. */
  base: string
  hrefOf: (route: Route) => string
  onNavigate: (route: Route) => void
  /** What the views are in. `null` when that is the whole window. */
  frame: HTMLElement | null
  besideResource?: ((resource: Resource) => ReactNode) | undefined
  besideAction?: ((action: Action) => ReactNode) | undefined
}

/** The folder of a page, such as `/studio/` for `/studio` and `/studio/index.html`. */
export const folderOf = (pathname: string) => `${pathname.replace(/index\.html$/, '').replace(/\/+$/, '')}/`

/** Ash Studio alone, with the route in the hash of its address. */
const ALONE: Page = {
  get base() {
    return folderOf(location.pathname)
  },
  hrefOf: hashOf,
  onNavigate: navigate,
  frame: null,
}
const Current = createContext(ALONE)
export const PageProvider = Current.Provider
export const usePage = () => useContext(Current)

/** A link to a route. The page around it decides what happens with a usual click, and the browser with all others. */
export function RouteLink({ route, ...props }: { route: Route } & Omit<ComponentProps<'a'>, 'href' | 'onClick'>) {
  const { hrefOf, onNavigate } = usePage()
  const onClick = (event: MouseEvent) => {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
    event.preventDefault()
    onNavigate(route)
  }
  return <a {...props} href={hrefOf(route)} onClick={onClick} />
}
