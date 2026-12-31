// Written by vendor/sync.mjs: only what the page uses.
export { defineMessages, LanguageProvider, LOCALES, type Lang } from './i18n';
export { useKitText } from './text';
export { applyRail, applyTheme, THEME_KEY, useTheme } from './preferences';
export { holdZoomOnFields } from './viewport';
export { useAction } from './hooks/useAction';
export { COMPACT, useMediaQuery } from './hooks/useMediaQuery';
export { urlCodecs, useTableQuery, useUrlState, type UrlFields } from './hooks/useUrlState';
export { AppLink, Centered, MoreLink, Page, PageLoading, Panel, TimeAgo } from './components/common';
export { ConfirmProvider, useConfirm } from './components/ConfirmProvider';
export { AppFrame, NotFound, type Brand } from './shell/AppFrame';
export { CommandPalette, usePaletteKeys, type PaletteTools } from './shell/CommandPalette';
export { Sidebar } from './shell/Sidebar';
