import { useEffect, useMemo, useState, type ReactNode } from 'react'
import type { Action, Blueprint, Resource } from './blueprint.ts'
import { calledIn, Speaking, type LanguageId } from './i18n/index.tsx'
import { blueprintUrl, useLive } from './lib/live.ts'
import { modelOf, type Route } from './lib/model.ts'
import { PageProvider } from './lib/page.tsx'
import { Beginning, useSelection, Views } from './Views.tsx'
import './tokens.css'
import './base.css'
import './embed.css'

/*
 * Ash Studio inside of another page, which has a list, a search, and a choice of the language and theme of its own.
 * Nothing here changes the document, its address or its title.
 */

export type { Action, Blueprint, Resource } from './blueprint.ts'
export type { LanguageId } from './i18n/index.tsx'
export type { Route } from './lib/model.ts'

export interface StudioProps {
  /** The address of the folder with `blueprint.json` and `types.ts`, with a `/` at the end. */
  base: string
  route: Route
  onNavigate: (route: Route) => void
  /** For links that can be opened in a new tab. */
  hrefOf: (route: Route) => string
  language: LanguageId
  theme: 'light' | 'dark'
  /** Something of the page around it at a resource or an action, such as a link to its records. */
  besideResource?: ((resource: Resource) => ReactNode) | undefined
  besideAction?: ((action: Action) => ReactNode) | undefined
}

/** The canvas or the fields for a route, with the inspector. It fills its parent, which needs a height. */
export function StudioView({ route, language, theme, ...page }: StudioProps): ReactNode {
  const { base, onNavigate, hrefOf, besideResource, besideAction } = page
  const [frame, setFrame] = useState<HTMLElement | null>(null)
  const context = useMemo(
    () => ({ base, onNavigate, hrefOf, besideResource, besideAction, frame }),
    [base, onNavigate, hrefOf, besideResource, besideAction, frame],
  )
  return (
    <div ref={setFrame} className="ash-studio" data-theme={theme} lang={language}>
      {/* The sizes of the cards depend on the room that there is. */}
      {frame && (
        <PageProvider value={context}>
          <Speaking language={language}>
            <Inside route={route} theme={theme} base={base} frame={frame} onNavigate={onNavigate} />
          </Speaking>
        </PageProvider>
      )}
    </div>
  )
}

function Inside({ route, theme, base, frame, onNavigate }: Pick<StudioProps, 'route' | 'theme' | 'base' | 'onNavigate'> & { frame: HTMLElement }) {
  const live = useLive(blueprintUrl(base))
  const model = useMemo(() => live.blueprint && modelOf(live.blueprint), [live.blueprint])
  const [selection, setSelection] = useSelection(route)

  const isOpen = selection !== null
  useEffect(() => {
    if (!isOpen) return
    const onKeyDown = (event: KeyboardEvent) => {
      const { target } = event
      // What is open in the page around it, such as a dialog, closes itself.
      const isElsewhere = target instanceof Element && target !== document.body && !frame.contains(target)
      if (event.key === 'Escape' && !event.defaultPrevented && !isElsewhere) setSelection(null)
    }
    addEventListener('keydown', onKeyDown)
    return () => removeEventListener('keydown', onKeyDown)
  }, [isOpen, frame, setSelection])

  if (!model) return <Beginning connection={live.connection} />
  return <Views {...{ route, live, model, theme, selection, onNavigate }} onSelect={setSelection} />
}

/** The document, which is the same one and only read once when there is a `StudioView` with this `base` as well. */
export const useBlueprint = (base: string): Blueprint | null => useLive(blueprintUrl(base)).blueprint

export interface ActionName {
  id: string
  /** The name of its resource in the code, such as `Order`. */
  resource: string
  name: string
  /** What people call it, when that says more than `name`. */
  label?: string
  type: Action['type']
}
/** All actions with what people call them, for a list or a search. */
export function namesOf({ actions, resources }: Blueprint, language: LanguageId): ActionName[] {
  const names = new Map(resources.map(({ id, name }) => [id, name]))
  return actions.map(({ id, resource, name, labels, type }) => {
    const label = calledIn(language, name, labels)
    return { id, resource: names.get(resource) ?? resource, name, type, ...(label && { label }) }
  })
}
