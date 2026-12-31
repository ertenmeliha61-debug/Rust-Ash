const PATHS = {
  search: 'M7 3a4 4 0 1 1 0 8a4 4 0 0 1 0-8ZM10 10l3.2 3.2',
  close: 'M4 4l8 8M12 4l-8 8',
  back: 'M9.5 4L5.5 8l4 4',
  menu: 'M2.5 5h11M2.5 11h11',
  copy: 'M6 6h7v7H6ZM10 6V3H3v7h3',
  done: 'M3.5 8.5l3 3l6-7',
  language: 'M8 2.2a5.8 5.8 0 1 1 0 11.6a5.8 5.8 0 0 1 0-11.6ZM2.4 8h11.2M8 2.2c1.7 1.6 2.5 3.5 2.5 5.8s-.8 4.2-2.5 5.8c-1.7-1.6-2.5-3.5-2.5-5.8s.8-4.2 2.5-5.8Z',
  system: 'M2.5 3.5h11v7h-11ZM6 13h4',
  light: 'M8 5.2a2.8 2.8 0 1 1 0 5.6a2.8 2.8 0 0 1 0-5.6ZM8 1.5v1M8 13.5v1M1.5 8h1M13.5 8h1M3.4 3.4l.7.7M11.9 11.9l.7.7M3.4 12.6l.7-.7M11.9 4.1l.7-.7',
  dark: 'M13 9.6A5.5 5.5 0 0 1 6.4 3a5.5 5.5 0 1 0 6.6 6.6Z',
} as const

export function Icon({ name }: { name: keyof typeof PATHS }) {
  return (
    <svg
      viewBox="0 0 16 16"
      width="16"
      height="16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={PATHS[name]} />
    </svg>
  )
}
