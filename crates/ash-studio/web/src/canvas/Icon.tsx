import type { StepKind } from '../blueprint.ts'

const PATHS = {
  // Kinds of steps
  cast: 'M2.5 8h6M6 5l3 3l-3 3M12.5 3v10',
  validation: 'M3 8.5l3.2 3.2L13 5',
  change: 'M3 13l.6-2.8L10.8 3l2.2 2.2l-7.2 7.2Z',
  preparation: 'M2.5 5h6M12 5h1.5M2.5 11H4M7.5 11h6M10.2 3.3v3.4M5.8 9.3v3.4',
  filter: 'M2.5 3.5h11L9.5 8.5v4l-3-1.5V8.5Z',
  policy: 'M8 2.2l5 1.8v3.6c0 3-2 5-5 6.2c-3-1.2-5-3.2-5-6.2V4Z',
  hook: 'M10 2.3a1.5 1.5 0 1 1 0 3a1.5 1.5 0 0 1 0-3ZM10 5.3v5.2a3.2 3.2 0 0 1-6.4 0V8.6l2.2 1.8',
  read: 'M8 2.5v7M5 6.8l3 3l3-3M3 13h10',
  write: 'M8 10V3M5 5.8l3-3l3 3M3 13h10',
  function: 'M10.8 3.4C9 2.4 8.2 3.6 7.9 5L6.6 11c-.3 1.5-1.2 2.4-2.8 1.6M5.6 6.8h4.6',
  reactor: 'M8 2.2a1.6 1.6 0 1 1 0 3.2a1.6 1.6 0 0 1 0-3.2ZM4 10.6a1.6 1.6 0 1 1 0 3.2a1.6 1.6 0 0 1 0-3.2ZM12 10.6a1.6 1.6 0 1 1 0 3.2a1.6 1.6 0 0 1 0-3.2ZM7.2 5.3L4.9 10.7M8.8 5.3l2.3 5.4',
  signal: 'M8 7a1 1 0 1 1 0 2a1 1 0 0 1 0-2ZM5.4 5.4a3.7 3.7 0 0 0 0 5.2M10.6 5.4a3.7 3.7 0 0 1 0 5.2M3.4 3.4a6.5 6.5 0 0 0 0 9.2M12.6 3.4a6.5 6.5 0 0 1 0 9.2',
  publish: 'M2.5 6.5v3h2.4L10 12.5v-9L4.9 6.5ZM12.5 6.2a3 3 0 0 1 0 3.6',
  return: 'M13 3.5v3.5a2 2 0 0 1-2 2H3.5M6.5 6L3.5 9l3 3',
  // What extensions add
  cache: 'M9 2.2L3.5 9H8l-1 4.8L12.5 7H8Z',
  limit: 'M3.2 12a5.8 5.8 0 1 1 9.6 0M8 9l2.6-3',
  lock: 'M3.8 7.3h8.4v6.2H3.8ZM5.5 7.3V5.2a2.5 2.5 0 0 1 5 0v2.1',
  job: 'M4 2.5h8M4 13.5h8M5.2 2.5c0 3 5.6 4 5.6 5.5s-5.6 2.5-5.6 5.5M10.8 2.5c0 3-5.6 4-5.6 5.5s5.6 2.5 5.6 5.5',
  mail: 'M2.5 3.8h11v8.6h-11ZM2.8 4.3L8 8.8l5.2-4.5',
  file: 'M4 2.5h5l3 3v8H4ZM9 2.5v3h3',
  remote: 'M3 5.8h9.5M9.8 3l2.8 2.8l-2.8 2.8M13 10.6H3.5M6.2 7.8l-2.8 2.8l2.8 2.8',
  identity: 'M8 2.6a2.7 2.7 0 1 1 0 5.4a2.7 2.7 0 0 1 0-5.4ZM3 13.4c.5-2.6 2.3-3.7 5-3.7s4.5 1.1 5 3.7',
  history: 'M3 8a5 5 0 1 0 1.5-3.6M3 2.5v2.8h2.8M8 5.4V8l1.9 1.2',
  state: 'M4.5 5.8a2.2 2.2 0 1 1 0 4.4a2.2 2.2 0 0 1 0-4.4ZM6.7 8h6.8M10.8 5.3L13.5 8l-2.7 2.7',
  search: 'M7 3a4 4 0 1 1 0 8a4 4 0 0 1 0-8ZM10 10l3.2 3.2',
  switch: 'M5.3 4.8h5.4a3.2 3.2 0 1 1 0 6.4H5.3a3.2 3.2 0 0 1 0-6.4ZM10.7 7a1 1 0 1 1 0 2a1 1 0 0 1 0-2Z',
  other: 'M8 2.3l1.5 4.2L13.7 8l-4.2 1.5L8 13.7l-1.5-4.2L2.3 8l4.2-1.5Z',
  // How actions start by themselves
  schedule: 'M8 2.5a5.5 5.5 0 1 1 0 11a5.5 5.5 0 0 1 0-11ZM8 4.9V8l2.2 1.4',
  condition: 'M2.5 3.5h11L9.5 8.5v4l-3-1.5V8.5Z',
  webhook: 'M13.3 4v8M2.7 8h7.5M7.3 5l3 3l-3 3',
  // What takes part
  resource: 'M3 4.2c0-1 2.2-1.7 5-1.7s5 .7 5 1.7s-2.2 1.7-5 1.7s-5-.7-5-1.7ZM3 4.2v7.6c0 1 2.2 1.7 5 1.7s5-.7 5-1.7V4.2M3 8c0 1 2.2 1.7 5 1.7s5-.7 5-1.7',
  // Marks of the steps of a reactor
  undo: 'M5.5 3L2.5 6l3 3M2.5 6h6.5a4 4 0 0 1 0 7.5H6',
  compensate: 'M8 2.5a5.5 5.5 0 1 1 0 11a5.5 5.5 0 0 1 0-11ZM8 5.5v5M5.5 8h5',
  retry: 'M13 8a5 5 0 1 1-1.5-3.6M13 2.5v2.8h-2.8',
  conditional: 'M8 2.5L13.5 8L8 13.5L2.5 8Z',
  // What functions do
  compute: 'M3.5 6h9M3.5 10h9',
  fail: 'M8 2.5a5.5 5.5 0 1 1 0 11a5.5 5.5 0 0 1 0-11ZM6.2 6.2l3.6 3.6M9.8 6.2l-3.6 3.6',
  unseen: 'M1.8 8C3.4 5.2 5.5 3.9 8 3.9S12.6 5.2 14.2 8C12.6 10.8 10.5 12.1 8 12.1S3.4 10.8 1.8 8ZM3.2 13.4L12.8 2.6',
  to: 'M3 8h9.5M9 4.5L12.5 8L9 11.5',
  // Buttons
  open: 'M6 4h6v6M12 4l-7.5 7.5',
  plus: 'M8 3.5v9M3.5 8h9',
  minus: 'M3.5 8h9',
  fit: 'M3 6V3h3M10 3h3v3M13 10v3h-3M6 13H3v-3',
  key: 'M5.5 7.5a3 3 0 1 1 0 6a3 3 0 0 1 0-6ZM7.7 8.3L13 3M10.5 5.5l2 2',
} satisfies Record<StepKind, string> & Record<string, string>

export function Icon({ name, className }: { name: keyof typeof PATHS; className?: string | undefined }) {
  return (
    <svg
      className={className}
      viewBox="0 0 16 16"
      width="16"
      height="16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={PATHS[name]} />
    </svg>
  )
}
