import { useMemo, useSyncExternalStore } from 'react'
import type { Blueprint } from '../blueprint.ts'

const EVERY = 2000
const TIMEOUT = 10_000

export type Connection =
  | { state: 'loading' }
  | { state: 'connected' }
  /** The backend can not be reached, because it is being compiled again, say. */
  | { state: 'waiting' }
  /** It answers, but not with something that this page can show. */
  | { state: 'failed'; problem: 'no_blueprint' | 'other_version'; url: string }

export interface Live {
  /** The last one that was read. It stays while the backend is away. */
  blueprint: Blueprint | null
  connection: Connection
  /** The ids of actions and resources that are new or different, until somebody opens them. */
  changed: ReadonlySet<string>
  onSeen: (id: string) => void
}

const NONE: ReadonlySet<string> = new Set()

/** What is in the folder of the document, see `Page.base`. */
export const blueprintUrl = (base: string) => `${base}blueprint.json`
export const runsUrl = (base: string) => `${base}runs.json`
/** The types of all actions, for the code of clients. */
export const typesUrl = (base: string) => `${base}types.ts`

/** An action is also different when a reactor that it runs is. Lines move when something above them is edited, which does not change what the code does. */
const contentOf = (item: unknown) =>
  JSON.stringify(item, (key, value) => (key === 'source' && value ? { ...value, line: 0 } : value))

export function changesBetween(before: Blueprint, after: Blueprint): string[] {
  const all = ({ actions, resources, reactors }: Blueprint) => [
    ...actions.map((action) => {
      const links = action.stages.flatMap(({ steps }) => steps.flatMap((step) => step.links))
      const isRun = ({ id }: { id: string }) => links.some((link) => link.kind === 'reactor' && link.id === id)
      return { id: action.id, action, runs: reactors.filter(isRun) }
    }),
    ...resources,
  ]
  const known = new Map(all(before).map((item) => [item.id, contentOf(item)]))
  return all(after)
    .filter((item) => known.get(item.id) !== contentOf(item))
    .map((item) => item.id)
}

class Unusable extends Error {
  constructor(readonly problem: 'no_blueprint' | 'other_version') {
    super(problem)
  }
}

async function read(url: string, signal: AbortSignal): Promise<Blueprint> {
  const response = await fetch(url, {
    cache: 'no-cache',
    signal: AbortSignal.any([signal, AbortSignal.timeout(TIMEOUT)]),
  })
  if (response.status >= 500) throw new Error(`the status ${response.status}`)
  const text = await response.text()
  let answer: Partial<Blueprint> | null = null
  try {
    answer = JSON.parse(text)
  } catch {
    // Said below, like for JSON that is something else.
  }
  if (!response.ok || !answer?.format) {
    throw new Unusable('no_blueprint')
  }
  if ((answer.format as number) !== 1) {
    throw new Unusable('other_version')
  }
  return answer as Blueprint
}

type State = Omit<Live, 'onSeen'>
/** A document that is followed as long as somebody looks at it. What was read stays, for whoever comes back. */
class Source {
  state: State = { blueprint: null, connection: { state: 'loading' }, changed: NONE }
  private listeners = new Set<() => void>()
  private stop = () => {}

  constructor(private url: string) {}

  subscribe = (listener: () => void) => {
    if (this.listeners.size === 0) this.stop = this.start()
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
      if (this.listeners.size === 0) this.stop()
    }
  }
  onSeen = (id: string) => {
    const { changed } = this.state
    if (changed.has(id)) this.set({ changed: new Set([...changed].filter((one) => one !== id)) })
  }
  private set(next: Partial<State>) {
    this.state = { ...this.state, ...next }
    this.listeners.forEach((listener) => listener())
  }
  private show(next: Blueprint) {
    const { blueprint, changed, connection } = this.state
    if (blueprint?.app.revision === next.app.revision && connection.state === 'connected') return
    if (!blueprint) return this.set({ blueprint: next, connection: { state: 'connected' } })
    const isSame = blueprint.app.revision === next.app.revision
    this.set({
      connection: { state: 'connected' },
      ...(!isSame && { blueprint: next, changed: new Set([...changed, ...changesBetween(blueprint, next)]) }),
    })
  }
  private start(): () => void {
    const stop = new AbortController()
    let timer: ReturnType<typeof setTimeout> | undefined
    let asleep = false
    const poll = async () => {
      try {
        const next = await read(this.url, stop.signal)
        if (stop.signal.aborted) return
        this.show(next)
      } catch (error) {
        if (stop.signal.aborted) return
        const connection: Connection = error instanceof Unusable ? { state: 'failed', problem: error.problem, url: this.url } : { state: 'waiting' }
        if (JSON.stringify(connection) !== JSON.stringify(this.state.connection)) this.set({ connection })
      }
      if (document.visibilityState === 'visible') timer = setTimeout(poll, EVERY)
      else asleep = true
    }
    const wake = () => {
      if (!asleep || document.visibilityState !== 'visible') return
      asleep = false
      void poll()
    }

    if (import.meta.env.DEV && new URLSearchParams(location.search).has('fixture')) {
      void import('../fixtures/shop.ts').then(({ shop }) => this.show(shop))
      return () => {}
    }
    void poll()
    document.addEventListener('visibilitychange', wake)
    return () => {
      stop.abort()
      clearTimeout(timer)
      document.removeEventListener('visibilitychange', wake)
    }
  }
}
/** By their addresses, so that everybody who looks at the same one shares it. */
const sources = new Map<string, Source>()

export function useLive(url: string): Live {
  let source = sources.get(url)
  if (!source) sources.set(url, (source = new Source(url)))
  const { subscribe, onSeen } = source
  const state = useSyncExternalStore(subscribe, () => source.state)
  return useMemo(() => ({ ...state, onSeen }), [state, onSeen])
}
