export type Theme = 'system' | 'light' | 'dark';

/** `system` follows the device, also when the device changes later. */
export function applyTheme(theme: Theme, root: HTMLElement = document.documentElement) {
  if (theme === 'system') delete root.dataset['theme'];
  else root.dataset['theme'] = theme;
}
