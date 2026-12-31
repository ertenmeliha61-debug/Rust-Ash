import { useEffect, useState } from 'react'
import type { Action, Trigger } from '../blueprint.ts'
import { runsUrl } from './live.ts'
import { laterOf, type Model } from './model.ts'

/** What `runs.json` says about the actions that start by themselves or later. `src/runs.rs` writes it. */
export interface Report {
  /** `none` when no job queue runs in the backend, and `failed` when it can not say anything now. */
  queue: 'none' | 'works' | 'failed'
  runs: Run[]
}
export interface Run {
  /** The id of an action. */
  action: string
  /** The name of a trigger, or `null` for what other actions have asked for. */
  trigger: string | null
  /** As in ISO 8601, in UTC. */
  next: string | null
  last: string | null
  /** Whether the last one has worked. `null` when there was none, or it still runs. */
  worked: boolean | null
  error: string | null
  waiting: number
  running: number
  failed: number
}

const EVERY = 4000
const TIMEOUT = 10_000

async function read(base: string, signal: AbortSignal): Promise<Report> {
  if (import.meta.env.DEV && new URLSearchParams(location.search).has('fixture')) {
    return (await import('../fixtures/shop.ts')).report()
  }
  const response = await fetch(runsUrl(base), { cache: 'no-store', signal: AbortSignal.any([signal, AbortSignal.timeout(TIMEOUT)]) })
  if (!response.ok) throw new Error(`the status ${response.status}`)
  return response.json()
}

/** The last report, and when it was read. It is read again every few seconds, as long as somebody can see it. */
export function useRuns(base: string): { report: Report | null; at: Date } {
  const [state, setState] = useState<{ report: Report | null; at: Date }>({ report: null, at: new Date() })
  useEffect(() => {
    const stop = new AbortController()
    let timer: ReturnType<typeof setTimeout> | undefined
    const poll = async () => {
      clearTimeout(timer)
      if (document.visibilityState !== 'visible') return
      const report = await read(base, stop.signal).catch((): Report => ({ queue: 'failed', runs: [] }))
      if (stop.signal.aborted) return
      // What was known before still helps while the backend does not answer.
      setState((now) => ({ report: report.queue === 'failed' && now.report ? { ...now.report, queue: 'failed' } : report, at: new Date() }))
      clearTimeout(timer)
      timer = setTimeout(poll, EVERY)
    }
    void poll()
    document.addEventListener('visibilitychange', poll)
    return () => {
      stop.abort()
      clearTimeout(timer)
      document.removeEventListener('visibilitychange', poll)
    }
  }, [base])
  return state
}

/** Whether there is a queue, which only matters when nothing in the document tells it already. */
export function useHasQueue(base: string, isKnown: boolean): boolean {
  const [has, setHas] = useState(false)
  useEffect(() => {
    if (isKnown) return
    const stop = new AbortController()
    read(base, stop.signal).then(
      ({ queue }) => setHas(queue !== 'none'),
      () => {},
    )
    return () => stop.abort()
  }, [base, isKnown])
  return isKnown || has
}

/** Whether the document has something that starts by itself or later. */
export const startsLater = ({ blueprint }: Model) => blueprint.actions.some((action) => action.triggers.length > 0 || laterOf(action).length > 0)

export interface Row {
  action: Action
  trigger: Trigger | null
  /** `null` when the queue does not know it yet. It can also have a trigger that the document does not know. */
  run: Run | null
}
/** Every trigger, and every action that others run later. A webhook only waits for its call, so it is not here without runs. */
export function rowsOf(model: Model, runs: Run[]): Row[] {
  const find = (action: string, trigger: string | null) => runs.find((run) => run.action === action && run.trigger === trigger) ?? null
  const later = new Set(model.blueprint.actions.flatMap(laterOf))
  return model.blueprint.actions.flatMap((action) => [
    ...action.triggers.map((trigger) => ({ action, trigger, run: find(action.id, trigger.name) })).filter(({ trigger, run }) => run || trigger.kind !== 'webhook'),
    ...(later.has(action.id) && !find(action.id, null) ? [{ action, trigger: null, run: null }] : []),
    ...runs
      .filter((run) => run.action === action.id && !action.triggers.some(({ name }) => name === run.trigger))
      .map((run) => ({ action, trigger: null, run })),
  ])
}

const UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ['year', 31_536_000],
  ['month', 2_592_000],
  ['day', 86_400],
  ['hour', 3600],
  ['minute', 60],
  ['second', 1],
]
/** `in 5 minutes`, `2 days ago` */
export function relative(language: string, time: string, now: Date): string {
  const seconds = Math.round((Date.parse(time) - now.getTime()) / 1000)
  const [unit, size] = UNITS.find(([, size]) => Math.abs(seconds) >= size) ?? UNITS.at(-1)!
  return new Intl.RelativeTimeFormat(language, { numeric: 'auto' }).format(Math.trunc(seconds / size), unit)
}
/** In the time zone of the reader. */
export const absolute = (language: string, time: string) => new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(time))
