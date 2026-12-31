/**
 * Safari on an iPhone or an iPad zooms the page into a field whose text is
 * smaller than 16px as soon as it takes the focus, and leaves it zoomed. A
 * maximum scale stops that; Safari there lets people pinch to zoom all the
 * same (elsewhere it would forbid zooming, so it is set on those devices
 * only). Call it once, before the first render.
 */
export function holdZoomOnFields(nav: Pick<Navigator, 'userAgent' | 'maxTouchPoints'> = navigator): void {
  const ios =
    /iPhone|iPad|iPod/.test(nav.userAgent) || (/Macintosh/.test(nav.userAgent) && nav.maxTouchPoints > 1);
  if (!ios) return;
  const meta = document.querySelector<HTMLMetaElement>('meta[name="viewport"]');
  if (meta && !meta.content.includes('maximum-scale')) meta.content += ', maximum-scale=1';
}
