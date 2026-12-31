// The calls of the page: `src/lib.rs` has the routes.

import { type Fields, type Json, type Labels, type SchemaDoc, type Section } from './schema';

export interface Problem {
  code: string;
  message: string;
  field?: string;
  /** Instead of `field`, when only all of them together are wrong. */
  fields?: string[];
}
/** Why a call has failed. `status` is 0 when there was no answer. */
export class Failure extends Error {
  constructor(
    readonly status: number,
    readonly problems: Problem[],
    readonly signIn: string | null = null,
    readonly title: string | null = null,
  ) {
    super(problems[0]?.message ?? 'no answer');
  }
}
/** Sent to the window when the session has ended in the meantime, or a section was taken away. */
export const ACCESS_CHANGED = 'ash-admin:access-changed';

async function ask<T>(path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  let response: Response;
  const isForm = body instanceof FormData;
  try {
    response = await fetch(`data/${path}`, {
      method: body === undefined ? 'GET' : 'POST',
      // The browser says itself what separates the parts of a form.
      headers: {
        ...(body === undefined ? {} : { 'x-ash-admin': '1' }),
        ...(body === undefined || isForm ? {} : { 'content-type': 'application/json' }),
      },
      body: body === undefined || isForm ? body : JSON.stringify(body),
      signal,
    });
  } catch (error) {
    if (error instanceof DOMException && error.name === 'AbortError') throw error;
    throw new Failure(0, [{ code: 'offline', message: 'no answer' }]);
  }
  const answer = await response.json().catch(() => null);
  if (response.ok && answer !== null) return answer as T;
  const problems: Problem[] = answer?.errors ?? [{ code: 'internal', message: `HTTP ${response.status}` }];
  const isTaken = problems.some(({ code }) => code === 'no_section' || code === 'not_owner' || code === 'not_staff');
  if (body !== undefined && (response.status === 401 || isTaken)) window.dispatchEvent(new Event(ACCESS_CHANGED));
  throw new Failure(response.status, problems, answer?.sign_in ?? null, answer?.title ?? null);
}

export interface ListWanted {
  resource: string;
  view?: string;
  filter?: Json;
  search?: string;
  sort?: string;
  fields?: string[];
  page?: number;
  size?: number;
  after?: string;
  before?: string;
}
export interface Listed {
  records: Fields[];
  more: boolean;
  count: number | null;
  after: string | null;
  before: string | null;
}
export type Called = { record?: Fields; deleted?: Fields; value?: Json };

export type JobState = 'waiting' | 'running' | 'dead' | 'done' | 'cancelled';
interface OfAction {
  resource: string;
  resource_labels: Labels;
  action: string;
  action_labels: Labels | null;
}
export interface Job extends OfAction {
  id: string;
  trigger: string | null;
  state: JobState;
  attempts: number;
  max_attempts: number;
  error: string | null;
  run_at: string;
  inserted_at: string;
  started_at: string | null;
  finished_at: string | null;
  key: Fields | null;
  input?: Fields | null;
  hidden_input?: boolean;
}
export interface Group extends OfAction {
  trigger: string | null;
  waiting: number;
  running: number;
  next: string | null;
}
export interface Schedule extends OfAction {
  name: string;
  kind: 'schedule' | 'condition' | 'webhook';
  title: Labels;
  timezone: string | null;
  can_run: boolean;
  next: string | null;
  last: string | null;
  worked: boolean | null;
  error: string | null;
}
export interface JobsDoc {
  queue: boolean;
  /** Whether all jobs can be listed, and not only those that were given up. */
  complete: boolean;
  counts: { waiting: number; running: number; dead: number };
  jobs: Job[];
  more: boolean;
  groups: Group[];
  schedules: Schedule[];
}

export interface Person {
  key: Fields;
  name: string;
  /** Always has everything. */
  owner: boolean;
  sections: Section[];
  /** Whether an owner has said so. Otherwise it is what everybody has. */
  stored: boolean;
  /** What the code of the application gives, which nobody can take away here. */
  fixed: Section[];
  given_by: string | null;
  given_at: string | null;
}
export interface PeopleDoc {
  people: Person[];
  count: number;
  /** Whether the application says who the people are. */
  known: boolean;
}

export const api = {
  people: (search: string, page: number, size: number, signal?: AbortSignal) =>
    ask<PeopleDoc>('people', { search, page, size }, signal),
  /** `null` for what everybody has. */
  give: (key: Fields, sections: Section[] | null) => ask<{ person: Person }>('people/give', { key, sections }),
  schema: (signal?: AbortSignal) => ask<SchemaDoc>('schema.json', undefined, signal),
  list: (wanted: ListWanted, signal?: AbortSignal) => ask<Listed>('list', wanted, signal),
  record: (resource: string, key: Fields, signal?: AbortSignal) =>
    ask<{ record: Fields }>('record', { resource, key }, signal),
  call: (resource: string, action: string, input: Fields, key?: Fields) =>
    ask<Called>('call', { resource, action, input, key }),
  upload: (resource: string, action: string, input: Fields, files: [string, File][], key?: Fields) => {
    const form = new FormData();
    form.append('call', JSON.stringify({ resource, action, input, key }));
    files.forEach(([name, file]) => form.append(name, file, file.name));
    return ask<Called>('upload', form);
  },
  jobs: (state: JobState, page: number, size: number, signal?: AbortSignal) =>
    ask<JobsDoc>('jobs', { state, page, size }, signal),
  job: (id: string, signal?: AbortSignal) => ask<{ job: Job }>('job', { id }, signal),
  retry: (id: string) => ask<object>('job/retry', { id }),
  cancel: (id: string) => ask<object>('job/cancel', { id }),
  run: ({ resource, action, name }: Schedule) => ask<object>('schedule/run', { resource, action, name }),
};
