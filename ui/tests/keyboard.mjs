// What somebody without a pointer meets on a page. Used by the tests of the app and of the web.

const CONTROLS = 'button, a[href], input, select, textarea, summary, [role="switch"], [role="slider"], [tabindex]';

/** Walks a page with Tab. Gives back what is wrong, in words; nothing when all is well. */
export async function keyboardTroubles(page, most = 400) {
  const trouble = new Set(
    await page.evaluate((CONTROLS) => {
      const seen = (element) => element.checkVisibility({ opacityProperty: false, visibilityProperty: true }) && element.getClientRects().length > 0;
      const top = [...document.querySelectorAll('dialog[open]')].at(-1) ?? document;
      const own = [...top.querySelectorAll(CONTROLS)].filter((e) => seen(e) && !e.disabled && e.tabIndex >= 0 && !e.closest('[inert]'));
      own.forEach((e, i) => (e.dataset.walk = String(i)));
      const nameOf = (e) => (e.getAttribute('aria-label') ?? '') + (e.labels?.[0]?.textContent ?? '') + (e.getAttribute('aria-labelledby') ?? '') + (e.textContent ?? '') + [...e.querySelectorAll('img')].map((img) => img.alt).join('');
      const said = [];
      for (const e of own) if (!nameOf(e).trim() && !e.title) said.push(`no name: ${e.outerHTML.slice(0, 120)}`);
      // Something looks as if it could be pressed, and no key does it.
      for (const e of top.querySelectorAll('*'))
        if (seen(e) && getComputedStyle(e).cursor === 'pointer' && !e.closest(`${CONTROLS}, label`)) said.push(`only for a pointer: ${e.outerHTML.slice(0, 120)}`);
      return said;
    }, CONTROLS),
  );
  const reached = new Set();
  let before;
  for (let i = 0; i < most; i++) {
    await page.keyboard.press('Tab');
    const at = await page.evaluate(async () => {
      const e = document.activeElement;
      if (!e || e === document.body) return undefined;
      const rests = async () => {
        for (let last; last !== (last = e.getBoundingClientRect().left + e.getBoundingClientRect().top); ) await new Promise((done) => setTimeout(done, 60));
      };
      const covered = () => {
        const box = e.getBoundingClientRect();
        const middle = document.elementFromPoint(box.left + box.width / 2, box.top + Math.min(box.height / 2, 20));
        return !middle || !(e.contains(middle) || middle.contains(e) || middle.closest('label')?.contains(e));
      };
      // It may still be on its way into view, or a list has not begun to scroll to it.
      for (let i = 0; i < 5; i++) {
        await rests();
        if (!covered()) break;
      }
      const style = getComputedStyle(e);
      // A field may show it at its frame.
      const outlined = (part, pseudo) => part && getComputedStyle(part, pseudo).outlineStyle !== 'none' && parseFloat(getComputedStyle(part, pseudo).outlineWidth) > 0;
      const marked = outlined(e) || outlined(e, '::after') || outlined(e.parentElement) || outlined(e.nextElementSibling);
      return {
        walk: e.dataset.walk, html: e.outerHTML.slice(0, 120), marked: marked || style.boxShadow.includes('inset'),
        covered: covered(),
      };
    });
    // Past the end of the page, and on to its beginning.
    if (!at) continue;
    const key = at.walk ?? at.html;
    // A field for a time has more than one stop.
    if (key === before) continue;
    if (reached.has(key)) break;
    reached.add(key);
    before = key;
    if (!at.marked) trouble.add(`focus is not seen: ${at.html}`);
    if (at.covered) trouble.add(`focus is covered: ${at.html}`);
  }
  const missed = await page.evaluate((reached) => [...document.querySelectorAll('[data-walk]')].filter((e) => !reached.includes(e.dataset.walk)
    // Arrows go on inside a group.
    && !(e.type === 'radio' && [...document.getElementsByName(e.name)].some((other) => reached.includes(other.dataset.walk))) && e.checkVisibility() && !e.disabled).map((e) => e.outerHTML.slice(0, 120)), [...reached]);
  for (const html of missed) trouble.add(`not reached: ${html}`);
  return [...trouble];
}
