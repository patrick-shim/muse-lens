// Loaded into every Electron of a test before anything else. A test may run on a computer that
// somebody uses, so its windows are real but never seen there: drawn, shown and minimized as
// ever, only as clear as glass, and a click goes through them. A window that would be seen
// all the same ends the test with an error. On Linux the tests have a screen of their own.
const { app, dialog, Notification, Tray } = require('electron');

/** Not 0, because a system may take a window of nothing for one that is not there. */
const GLASS = 0.01;
const fail = (what) => {
  console.error(`A test must not show ${what} on the computer that runs it. See tests/fixtures/quiet.cjs.`);
  app.exit(87);
};

// Asked for by who sits at this computer: tests/fixtures/electron.mjs, `maySeeWindows`.
const seen = process.env.MUSELENS_TESTS_MAY_SHOW === '1';
if (!seen) app.on('browser-window-created', (_event, window) => {
  // This comes before a window is shown for the first time.
  if (window.isVisible()) return fail('a window from its first moment on');
  window.setOpacity(GLASS);
  window.setOpacity = () => {};
  window.setIgnoreMouseEvents(true);
  // Whoever types in another program goes on doing so.
  window.show = window.showInactive;
  window.focus = () => {};
  if (process.platform !== 'linux') window.on('show', () => window.getOpacity() > 2 * GLASS && fail('a window'));
});
for (const name of ['showMessageBox', 'showMessageBoxSync', 'showOpenDialog', 'showOpenDialogSync', 'showSaveDialog', 'showSaveDialogSync', 'showCertificateTrustDialog'])
  dialog[name] = () => fail('a question');
dialog.showErrorBox = (title, content) => {
  console.error(`${title}: ${content}`);
  fail('an error');
};
if (!seen) app.focus = () => {};
Notification.prototype.show = () => {};
// Its icon would be taken for that of the app which is in use. The app makes none unless it is
// packaged (`hasIcons` in src/main/startup/program.ts), and one that is made all the same is an error.
if (!seen && process.platform !== 'linux') {
  app.setActivationPolicy?.('accessory');
  for (const name of ['setImage', 'setToolTip', 'setContextMenu', 'setTitle']) Tray.prototype[name] = () => fail('an icon');
}
