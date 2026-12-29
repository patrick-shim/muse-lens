// Goes through the app as a curious owner: every button, switch, choice and field that comes into
// sight is used once. Each has to do something, or to say why it does not.
import { sleep } from './waiting.mjs';

/** Long enough for a server that is asked first. */
const PATIENCE = 12_000;
/** The words of a control without what differs from day to day and from profile to profile. */
const plain = (words) => words.replace(/soak_\w+|https?:\S+/g, '*').replace(/\d[\d.,:]*/g, '#');
// A choice among numbers, such as 1 or 3 minutes, and a value are told apart only by them.
const lines = (look) => look.lines.map((line) => (/^(aria-checked|aria-valuenow|value=)/.test(line) ? line : line.replace(/\d[\d.,:]*/g, '#')));
const more = (after, before) => {
  const left = [...before];
  return after.filter((line) => { const at = left.indexOf(line); if (at < 0) return true; left.splice(at, 1); return false; });
};

export class Walk {
  #hands;
  #app;
  #words;
  #tell;
  #used = new Set();
  /** What did nothing, said nothing, or could not be pressed. */
  wrong = [];
  count = 0;
  /**
   * `words`: what is written into a field, by a part of its name. A field without its words here is
   * an error, so none is forgotten. The last of them is the right one.
   */
  constructor({ hands, app, words, tell }) {
    this.#hands = hands; this.#app = app; this.#words = words; this.#tell = tell;
  }

  /** Until nothing new is in sight on any page. `leave` is not touched, and `last` only when nothing else is left. */
  async everything({ leave = /^$/, last = /^$/ } = {}) {
    let idle = 0;
    let filled = false;
    const pages = await this.#hands.evaluate(`document.querySelectorAll('nav button').length`);
    while (idle < pages * 2) {
      const look = await this.#settled();
      // What is chosen already is pressed once a neighbour of it is.
      const chosen = ({ kind, on }) => kind !== 'switch' && /true|page/.test(on ?? '') && kind !== 'summary';
      const fresh = look.controls.filter((each) => !each.off && !chosen(each) && !leave.test(each.name) && !this.#used.has(this.#key(look, each)));
      // A field before the button that sends it.
      const field = (each) => ('value' in each || each.options ? 0 : 1);
      const next = fresh.filter(({ name }) => !last.test(name)).sort((a, b) => field(a) - field(b))[0] ?? (idle >= pages || filled ? fresh[0] : undefined);
      // A form that was opened again is empty, and the browser's own word about that is not in the page.
      if (next?.kind === 'button' && look.dialog && !filled && (await this.#fill(look, true))) { filled = true; continue; }
      filled = false;
      if (next) { idle = 0; await this.#use(look, next); continue; }
      // Another page would empty them again, so the button is pressed at once.
      if (idle >= pages && (await this.#fill(look))) { filled = true; continue; }
      idle++;
      if (look.dialog) { await this.#hands.key('Escape'); continue; }
      await this.#turn();
    }
  }
  /** Once more what was pressed before, wherever it is. Empty fields before it are written again. */
  async again(name) {
    const pages = await this.#hands.evaluate(`document.querySelectorAll('nav button').length`);
    for (let page = 0; page <= pages; page++) {
      const find = async () => { const look = await this.#settled(); return [look, look.controls.find((each) => each.name === name)]; };
      let [look, control] = await find();
      if (control?.off && (await this.#fill(look, true))) [look, control] = await find();
      if (control && !control.off) return this.#use(look, control);
      await this.#turn();
    }
    throw new Error(`there is no ${name} to press`);
  }
  /** Writes into the empty fields again if a button that was never pressed waits for them. */
  async #fill(look, anyway = false) {
    const waits = look.controls.some((each) => each.off && !each.options && !('value' in each) && !this.#used.has(this.#key(look, each)));
    const empty = look.controls.filter((each) => 'value' in each && !each.value && !each.off && this.#written(each));
    if (!(waits || anyway) || !empty.length) return false;
    for (const each of empty) await this.#hands.write(each, this.#written(each));
    return true;
  }
  #written({ name }) { return Object.entries(this.#words).find(([part]) => name.includes(part))?.[1]; }
  /** On to the next page of the menu. */
  async #turn() {
    await this.#hands.evaluate(`(() => {
      const all = [...document.querySelectorAll('nav button')];
      all[(all.findIndex((each) => each.hasAttribute('aria-current')) + 1) % all.length].click();
    })()`);
    await sleep(300);
  }
  #key(look, { kind, name, under }) { return [look.dialog ?? (/^(메뉴|MuseLens)$/.test(under) ? '' : look.screen), plain(under), kind, plain(name)].join(' > '); }
  async #settled() {
    let look = await this.#hands.look();
    for (let i = 0; i < 6; i++) {
      await sleep(120);
      const again = await this.#hands.look();
      if (again.lines.length === look.lines.length) return again;
      look = again;
    }
    return look;
  }

  async #use(look, control) {
    const key = this.#key(look, control);
    this.#used.add(key);
    this.count++;
    try {
      if (control.options) {
        for (const [at] of control.options.entries()) if (at !== control.chosen) { await this.#does(key, look, () => this.#hands.choose(control, at)); break; }
      } else if (control.kind === 'slider') {
        // At its end it only goes back.
        const way = control.full ? 'ArrowLeft' : 'ArrowRight';
        await this.#does(key, look, async () => { await this.#hands.press(control); await this.#hands.key(way); await this.#hands.key(way); });
      } else if ('value' in control) {
        const words = this.#written(control);
        if (!words) throw new Error('the test has no words for this field');
        // What stands there already changes nothing, so it is written with one more letter, and put right.
        const same = control.value === words;
        await this.#does(key, look, () => this.#hands.write(control, same ? `${words}x` : words));
        if (same) await this.#hands.write(control, words);
      } else await this.#does(key, look, async () => { await this.#hands.press(control); if (/화살표로/.test(control.name)) await this.#hands.key('ArrowDown'); });
    } catch (error) {
      this.wrong.push(`${key}: ${error.message}`);
      this.#tell(`     WRONG ${key}: ${error.message}`);
    }
  }
  /** Something else is to be seen after it, something else was opened, or the owner reads why not. */
  async #does(key, before, act) {
    const since = Date.now();
    const was = lines(before);
    if ((await act()) === false) return;
    let seen = [];
    let opened = [];
    for (const end = Date.now() + PATIENCE; Date.now() < end; await sleep(100)) {
      const now = await this.#hands.look();
      opened.push(...(await this.#hands.opened()));
      seen = more(lines(now), was);
      if (!seen.length) seen = more(was, lines(now)).map((line) => `- ${line}`);
      if (now.theme !== before.theme) seen.push('another look');
      if (seen.length || opened.length) break;
    }
    // What it asked for may still be on its way.
    await sleep(250);
    const asked = (await this.#app.logs(40)).filter(({ time, fields }) => Date.parse(time) >= since && fields?.code === 'request' && fields.source === 'screen').map(({ fields }) => `${fields.request}=${fields.result}`);
    this.#tell(`     ${key}  ${asked.join(' ')}  | ${[...opened, ...seen].slice(0, 4).join(' / ').slice(0, 200)}`);
    if (!seen.length && !opened.length) throw new Error(`nothing came of it${asked.length ? ` (${asked.join(' ')})` : ''}`);
    if (asked.some((one) => /unknown_request|failed/.test(one))) throw new Error(`the app could not do it: ${asked.join(' ')}`);
    const { problems } = this.#hands;
    if (problems.length) throw new Error(`the page had an error: ${problems.splice(0).join('; ')}`);
  }
}
