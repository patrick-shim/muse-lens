/**
 * What this browser calls itself to Instagram: the system and the version of Chrome that are
 * really in the app, as other browsers made from Chromium do it. Electron would add the name
 * of the app and its own. Nothing else is told differently.
 */
export const browserName = (own: string): string =>
  own.replace(/(\(KHTML, like Gecko\)) .*?(Chrome\/[\d.]+) .*?(Safari\/[\d.]+)$/, '$1 $2 $3');
