import { createContext, use } from 'react';

/**
 * Where floating things (menus, tooltips, popovers) are mounted. A modal
 * dialog is in the browser's top layer and makes the rest of the page
 * inert, so what floats from inside a dialog must be mounted inside it.
 */
export const PortalContext = createContext<HTMLElement | null>(null);

export function usePortalContainer(): HTMLElement | undefined {
  return use(PortalContext) ?? undefined;
}
