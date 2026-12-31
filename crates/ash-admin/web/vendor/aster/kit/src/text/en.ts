// English: the kit's own words (the frame, the navigation, questions and
// errors). Every key here exists in the other languages too.
export const en = {
  'common.loading': 'Loading…',
  'common.close': 'Close',
  'common.confirm': 'Confirm',
  'common.cancel': 'Cancel',
  'common.language': 'Language',

  'confirm.type': 'Type {text} to confirm',

  'error.unknown': 'Error',
  'error.canceled': 'Cancelled',
  'error.invalid_argument': 'Invalid input',
  'error.deadline_exceeded': 'Timed out',
  'error.not_found': 'Not found',
  'error.already_exists': 'Already exists',
  'error.permission_denied': 'Not permitted',
  'error.resource_exhausted': 'Over the quota',
  'error.failed_precondition': 'Not possible now',
  'error.aborted': 'Changed meanwhile',
  'error.out_of_range': 'Out of range',
  'error.unimplemented': 'Not supported',
  'error.internal': 'Internal error',
  'error.unavailable': 'Unavailable',
  'error.data_loss': 'Data loss',
  'error.unauthenticated': 'Not signed in',

  'shell.search': 'Search',
  'shell.searchPlaceholder': 'Search pages and actions…',
  'shell.commandMenu': 'Command menu',
  'shell.noResults': 'Nothing matches.',
  'shell.goTo': 'Go to',
  'shell.actions': 'Actions',
  'shell.navigate': 'move',
  'shell.open': 'open',
  'shell.theme': 'Theme',
  'shell.themeDark': 'Dark theme',
  'shell.themeLight': 'Light theme',
  'shell.themeSystem': 'Follow the system',
  'shell.collapseSidebar': 'Collapse the sidebar',
  'shell.expandSidebar': 'Expand the sidebar',
  'shell.openNav': 'Open the menu',
  'shell.closeNav': 'Close the menu',

  'nav.label': 'Main navigation',
  'nav.show': 'Show {name}',
  'nav.hide': 'Hide {name}',

  'login.signOut': 'Sign out',

  'page.notFound': 'Page not found',
  'page.backHome': 'Back to the start',
  'page.forbidden': 'Not available',
  'page.forbiddenText': 'Your role does not include this page.',
} as const;

export type KitMessageKey = keyof typeof en;
