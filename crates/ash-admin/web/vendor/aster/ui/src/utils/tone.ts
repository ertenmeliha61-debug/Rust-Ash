/** The meaning a colour carries. Components take a tone, never a colour. */
export type Tone =
  'neutral' | 'ok' | 'warn' | 'bad' | 'info' | 'accent' | 'violet' | 'cyan' | 'pink' | 'lime';

/**
 * The hues of data series, in the order charts assign them. The order keeps
 * neighbours apart for colour-blind eyes in both themes (checked with a
 * deuteranopia/protanopia simulation: the closest pair among any first five
 * is ΔE ≥ 10); mint and amber, nearly one colour to such eyes, are far apart.
 */
export const SERIES = ['blue', 'mint', 'violet', 'red', 'cyan', 'amber', 'pink', 'lime'] as const;
export type Hue = (typeof SERIES)[number] | 'gray';

/** hueAt gives the nth series its hue; they repeat after eight. */
export function hueAt(index: number): Hue {
  return index < 0 ? 'gray' : SERIES[index % SERIES.length]!;
}
