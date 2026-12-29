// The hands and eyes of an owner: they press what the screen of the app shows, with the real mouse
// and keyboard of its browser, and see whether anything came of it. For an app that was started
// with `app.start({ open: true })`.
import { list, session } from './inside.mjs';
import { sleep, until } from './waiting.mjs';

/** Runs in the page. What can be pressed or filled in now, and all that can be read. */
const LOOK = `(() => {
  const text = (value) => (value ?? '').replace(/\\s+/g, ' ').trim();
  const shown = (each) => each.checkVisibility({ opacityProperty: true, visibilityProperty: true }) && each.getBoundingClientRect().width > 0;
  const open = [...document.querySelectorAll('dialog[open], :popover-open')].at(-1);
  const around = open ?? document.body;
  const called = (each) => text(each.getAttribute('aria-label') || (each.labels?.[0] ?? each).textContent || each.title || each.placeholder);
  const heading = (each) => {
    const group = each.closest('[role=radiogroup], section, li, form, .sui-panel, .sui-notice, header, nav');
    return text(group?.getAttribute('aria-label') || group?.querySelector('h1, h2, h3, b')?.textContent);
  };
  // What was in sight before keeps no number: a page under a dialog would answer to the same one.
  for (const each of document.querySelectorAll('[data-hand]')) delete each.dataset.hand;
  const controls = [...around.querySelectorAll('button, a[href], input, select, textarea, [role=slider], summary')].filter(shown).map((each, at) => {
    each.dataset.hand = at;
    return {
      at, kind: each.getAttribute('role') ?? each.localName, name: called(each), under: heading(each),
      off: each.disabled || each.getAttribute('aria-disabled') === 'true', why: text(each.title),
      on: (each.getAttribute('aria-checked') ?? each.getAttribute('aria-current') ?? each.getAttribute('aria-expanded')) || undefined,
      ...(each.localName === 'select' ? { options: [...each.options].map((o) => o.textContent), chosen: each.selectedIndex } : {}),
      ...(each.role === 'slider' ? { full: each.ariaValueNow === each.ariaValueMax } : {}),
      ...(/^(input|textarea)$/.test(each.localName) ? { value: each.value, type: each.type } : {}),
    };
  });
  // What moves by itself says nothing about a press.
  const lines = [];
  const read = (node) => {
    if (node.nodeType === 3) { const said = text(node.data); if (said) lines.push(said); return; }
    if (node.nodeType !== 1 || node.matches('.sui-ticker, script, style') || !node.checkVisibility()) return;
    for (const name of ['aria-checked', 'aria-current', 'aria-expanded', 'aria-invalid', 'aria-valuenow', 'aria-busy']) if (node.hasAttribute(name)) lines.push(name + '=' + node.getAttribute(name) + ' ' + text(node.getAttribute('aria-label') ?? node.textContent).slice(0, 40));
    if ('value' in node && node.localName !== 'li' && node.localName !== 'button') lines.push('value=' + node.value);
    if (node.disabled) lines.push('off ' + called(node));
    node.childNodes.forEach(read);
  };
  read(document.body);
  return { controls, lines, theme: document.documentElement.dataset.theme, dialog: open ? text(open.querySelector('h2')?.textContent) || open.id : undefined, screen: text(document.querySelector('nav [aria-current]')?.textContent) };
})()`;

export class Hands {
  #page;
  #program;
  /** What the page itself complained about. */
  problems = [];
  static async on(app) {
    const { main, pages } = app.looks;
    const hands = new Hands();
    const screen = await until('the screen of the app', 30, async () => (await list(pages).catch(() => [])).find(({ type, url }) => type === 'page' && url.startsWith('app:')));
    hands.#page = await session(screen.webSocketDebuggerUrl, ({ method, params }) => {
      if (method === 'Runtime.exceptionThrown') hands.problems.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
      if (method === 'Runtime.consoleAPICalled' && params.type === 'error') hands.problems.push(params.args.map(({ value, description }) => value ?? description).join(' '));
    });
    await hands.#page.ask('Runtime.enable');
    hands.#program = await session((await list(main))[0].webSocketDebuggerUrl);
    // What the app opens beside itself is only written down, and its questions are answered with yes.
    await hands.#main(`(() => {
      const require = process.getBuiltinModule('module').createRequire(process.cwd() + '/');
      const { shell, dialog } = require('electron');
      globalThis.opened ??= [];
      for (const name of ['openExternal', 'openPath', 'showItemInFolder']) shell[name] = async (what) => void globalThis.opened.push(name + ' ' + what);
      dialog.showMessageBox = async (...words) => { const asked = words.at(-1); globalThis.opened.push('question ' + asked.message); return { response: asked.buttons.length - 1, checkboxChecked: false }; };
    })()`);
    return hands;
  }
  async #main(expression) {
    const { result, exceptionDetails } = await this.#program.ask('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  }
  opened() { return this.#main('globalThis.opened.splice(0)'); }
  async evaluate(expression) {
    const { result, exceptionDetails } = await this.#page.ask('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  }
  look() { return this.evaluate(LOOK); }
  /** Where the mouse has to go for it, or what lies over it there. */
  #place(at) {
    return this.evaluate(`(() => {
      const each = document.querySelector('[data-hand="${at}"]');
      if (!each?.isConnected) return { gone: true };
      each.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
      const { left, top, width, height } = each.getBoundingClientRect();
      const x = left + width / 2, y = top + height / 2;
      const there = document.elementFromPoint(x, y);
      return { x, y, free: !!there && (each.contains(there) || there.contains(each) || !!each.labels?.[0]?.contains(there)), over: there?.className?.toString() };
    })()`);
  }
  /** Presses it with the mouse. False if it went away before that. */
  async press({ at }) {
    const { gone, x, y, free, over } = await this.#place(at);
    if (gone) return false;
    if (!free) throw new Error(`"${over}" lies over it`);
    for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased'])
      await this.#page.ask('Input.dispatchMouseEvent', { type, x, y, button: type === 'mouseMoved' ? 'none' : 'left', clickCount: 1 });
    return true;
  }
  /** Writes into a field as if typed. */
  async write(control, words) {
    await this.press(control);
    await this.evaluate(`document.querySelector('[data-hand="${control.at}"]')?.select?.()`);
    await this.#page.ask('Input.insertText', { text: words });
  }
  /** A list of the system opens outside the page, so this one is told what was chosen there. */
  choose({ at }, option) {
    return this.evaluate(`(() => {
      const each = document.querySelector('[data-hand="${at}"]');
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'selectedIndex').set.call(each, ${option});
      each.dispatchEvent(new Event('change', { bubbles: true }));
    })()`);
  }
  async key(key) {
    const code = { Escape: 27, ArrowRight: 39, ArrowLeft: 37 }[key];
    for (const type of ['keyDown', 'keyUp']) await this.#page.ask('Input.dispatchKeyEvent', { type, key, code: key, windowsVirtualKeyCode: code });
    await sleep(150);
  }
  /** As the screen is, for whoever looks into a failure. */
  async picture() {
    const { data } = await this.#page.ask('Page.captureScreenshot', { format: 'png' });
    return Buffer.from(data, 'base64');
  }
  close() { this.#page.close(); this.#program.close(); }
}

/** Does `act` while the windows of the app are open, and minimizes again those that were: on Windows
 *  a page in a minimized window has no size, so nothing on it can be pressed. The windows of a test
 *  are as clear as glass (`clients/desktop/tests/fixtures/quiet.cjs`). */
async function inOpenWindows(app, act) {
  const program = await session((await list(app.looks.main))[0].webSocketDebuggerUrl);
  const main = async (expression) => {
    const { result, exceptionDetails } = await program.ask('Runtime.evaluate', {
      expression: `(() => {
        const require = process.getBuiltinModule('module').createRequire(process.cwd() + '/');
        const { BrowserWindow } = require('electron');
        ${expression}
      })()`, returnByValue: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  let opened = [];
  try {
    // Without taking the keyboard from whoever sits there, where the system can do that.
    opened = await main(`const small = BrowserWindow.getAllWindows().filter((each) => each.isMinimized());
      for (const each of small) { each.showInactive(); if (each.isMinimized()) each.restore(); }
      return small.map(({ id }) => id);`);
    return await act();
  } finally {
    // Never in place of what went wrong before.
    if (opened.length) await main(`for (const id of ${JSON.stringify(opened)}) BrowserWindow.fromId(id)?.minimize();`).catch(() => {});
    program.close();
  }
}

/** The page of Instagram in the app, once it is lent to the owner: what is on it, and their mouse and keyboard there. */
export async function onInstagram(app) {
  const found = await until('the page of Instagram', 30, async () => (await list(app.looks.pages)).find(({ type, url }) => type === 'page' && url.startsWith('https:')));
  const page = await session(found.webSocketDebuggerUrl);
  const evaluate = async (expression) => (await page.ask('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })).result.value;
  const press = async (what) => {
    const at = await evaluate(`(() => { const { left, top, width, height } = document.querySelector('${what}').getBoundingClientRect(); return { x: left + width / 2, y: top + height / 2 }; })()`);
    for (const type of ['mousePressed', 'mouseReleased']) await page.ask('Input.dispatchMouseEvent', { type, ...at, button: 'left', clickCount: 1 });
  };
  return {
    evaluate,
    /** Answers the question that is on it, with `code` where it wants one. */
    answer: (code) => inOpenWindows(app, async () => {
      await until('the page to have a size', 20, () => evaluate(`document.querySelector('form button').getBoundingClientRect().width > 0 && innerWidth > 0 && innerHeight > 0`));
      if (await evaluate(`!!document.querySelector('form input')`)) {
        await press('form input');
        await page.ask('Input.insertText', { text: code });
      }
      await press('form button');
    }),
    close: () => page.close(),
  };
}
