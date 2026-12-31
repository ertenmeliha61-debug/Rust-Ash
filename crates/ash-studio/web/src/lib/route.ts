import { useMemo, useSyncExternalStore } from 'react'
import type { Route } from './model.ts'

export function hashOf(route: Route): string {
  if (route.view === 'action') return `#/action/${encodeURIComponent(route.id)}${route.tab ? `/${route.tab}` : ''}`
  return route.view === 'map' ? '#/' : `#/${route.view}`
}

/** Everything that is not a route is the map. */
export function routeOf(hash: string): Route {
  if (hash === '#/data') return { view: 'data' }
  if (hash === '#/runs') return { view: 'runs' }
  const [, id, tab] = /^#\/action\/([^/]+)(\/fields)?$/.exec(hash) ?? []
  if (!id) return { view: 'map' }
  try {
    return { view: 'action', id: decodeURIComponent(id), ...(tab && { tab: 'fields' }) }
  } catch {
    return { view: 'map' }
  }
}

export const navigate = (route: Route) => {
  location.hash = hashOf(route)
}

function subscribe(listener: () => void) {
  addEventListener('hashchange', listener)
  return () => removeEventListener('hashchange', listener)
}

export function useRoute(): Route {
  const hash = useSyncExternalStore(subscribe, () => location.hash)
  return useMemo(() => routeOf(hash), [hash])
}
