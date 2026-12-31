import type { Entry } from '../blueprint.ts'

/** Names, which are the same in all languages. Only the admin pages are called differently. */
export const PROTOCOL: Record<Exclude<Entry['protocol'], 'admin'>, string> = {
  rest: 'REST',
  graphql: 'GraphQL',
  mcp: 'MCP',
  realtime: 'Realtime',
  files: 'Files',
  rust: 'Rust',
}

const plain = (name: string) => name.toLowerCase().replace(/[\s_-]/g, '')
/** Whether a name for people says no more than the one in the code: `Order item` for `OrderItem`. */
export const isSameName = (name: string, label: string) => plain(name) === plain(label)
