import '@aster/ui/styles';
import './tokens.css';

import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { applyRail, applyTheme, holdZoomOnFields, THEME_KEY } from '@aster/kit';

import { App } from '@/App';

followBrowser();
applyTheme(); // before anything is painted
applyRail();
holdZoomOnFields();

/** Light or dark is what the browser asks for, until somebody chooses. The library would begin with dark. */
function followBrowser() {
  try {
    if (localStorage.getItem(THEME_KEY) === null) localStorage.setItem(THEME_KEY, 'system');
  } catch {
    // Without a storage, there is no choice to keep either.
  }
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
