/** What a bar for scrolling takes from a page on this computer. */
export const bar = { takes: 15 };
// For tests without Electron: the window that a page draws in by itself, around the fake page of the test.
export const pagesOf = (WebContents, screen) => ({
  BrowserWindow: class {
    webContents = new WebContents();
    sizes = [];
    gone = false;
    constructor(options) {
      this.options = options;
      const { loadURL } = this.webContents;
      Object.assign(this.webContents, {
        frames: [],
        executeJavaScript: async () => bar.takes,
        setFrameRate: (rate) => this.webContents.frames.push(rate),
        invalidate: () => {},
        navigationHistory: { canGoBack: () => false, clear: () => {} },
        loadURL: (url) => (url === 'about:blank' ? Promise.resolve() : loadURL.call(this.webContents, url)),
        window: this,
      });
    }
    setSize(...size) {
      this.sizes.push(size);
    }
    isDestroyed() {
      return this.gone;
    }
    destroy() {
      this.gone = true;
      this.webContents.close();
    }
  },
  screen: {
    getAllDisplays: () => [],
    getDisplayMatching: () => ({ bounds: { x: 0, y: 0, width: 1920, height: 1080 }, scaleFactor: 1.5 }),
    ...screen,
  },
});
/** Until a page is ready for its first address. */
export const ready = () => new Promise((done) => setImmediate(done));
