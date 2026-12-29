// How everything looks stands in one file of tokens, and the other styles name it. A part of
// tidy.mjs: what stands anywhere else with a color, size, space, corner, shadow or time of its own.
const COLOR = /#[0-9a-f]{3,8}\b|\b(?:rgb|hsl|hwb|lab|lch|oklab|oklch)a?\(/i;
/** What a value of a property may not hold, and what is to stand there. 0, shares and words stand for themselves. */
const VALUES = [
  [/^font(-size)?$/, /\d(?:px|r?em|pt)\b/, '--size-…'],
  [/^font(-weight)?$/, /(?<![\w.-])[1-9]00\b|(?<![\w.-])[1-9]50\b|\bbold(?:er)?\b/, '--weight-…'],
  [/^letter-spacing$/, /\d/, '--track-…'],
  [/^border(-[a-z]+)*-radius$/, /[1-9][\d.]*(?:px|r?em)\b/, '--radius-…'],
  // A ring without a blur is a line.
  [/^(?:box|text)-shadow$/, /(?<!(?<![\w.-])0 0 0 -?)(?<![\w.])[1-9][\d.]*px\b|(?<![\w.])0\.\d+px/, '--shadow-…'],
  // Up to 2 px puts something right for the eye, and beyond 40 it is the place of one thing.
  [/^(?:scroll-)?(?:padding|margin)(-[a-z]+)*$|^(?:row-|column-)?gap$/, /(?<![\w.])(?:[3-9]|[12]\d|3\d|40)(?:\.\d+)?px\b/, '--space-…'],
  [/^(?:transition|animation)(-[a-z]+)*$/, /(?<![\w-])\d[\d.]*m?s\b|cubic-bezier/, 'a time or --ease… of tokens.css'],
];

const bare = (text) => text.replace(/\/\*[^]*?\*\//g, (words) => words.replace(/[^\n]/g, ' '));
const lineAt = (text, at) => text.slice(0, at).split('\n').length;

/** Tags that a shared part draws, so a screen uses the part. */
const PARTS = { button: 'Button, ButtonLink or IconButton', dialog: 'Dialog', dl: 'Facts', img: 'Photo', input: 'TextField, Switch or TimeField', progress: 'ProgressBar', select: 'Select', textarea: 'TextArea' };
const TAG = /<(dialog|dl|img|input|progress|select|textarea)\b|<\w+[^<>]*className="sui-(button)[" ]/g;

/** A screen that reads or sends by itself cannot be drawn anew without touching what it does. */
const READS = /\bbridge\(\)|\bfetch\(|\bchange<|\brequests\.\w+\(|\blocalStorage\b|\bsetInterval\(|\bnew EventSource\b/g;

/** `of` holds the styles and screens, and the colors in `copies` have to be those of a token.
 * The parts stand in `parts`, and `own` holds the tags a file outside of it draws itself, for a reason. */
export function looks(files, { tokens, of, copies, parts, own = {} }) {
  const wrong = [];
  const known = bare(files.get(tokens) ?? '');
  if (!known) return [`${tokens} is gone: name the file of the tokens in "looks"`];
  const screens = [...files].filter(([file]) => of.some((start) => file.startsWith(start)) && /\.(css|tsx?)$/.test(file) && file !== tokens);
  const sources = [...screens.map(([, text]) => text), known].join('\n');
  for (const [file, text] of screens) {
    if (copies.includes(file)) continue;
    const code = bare(text);
    if (!file.endsWith('.css')) {
      for (const { index } of code.matchAll(/['"`][^'"`\n]*#[0-9a-f]{3,8}\b[^'"`\n]*['"`]/gi)) wrong.push(`${file}:${lineAt(code, index)} has a color of its own: name one of ${tokens}`);
      if (!parts || file.startsWith(parts)) continue;
      if (file.endsWith('.tsx')) for (const { 0: call, index } of code.matchAll(READS)) wrong.push(`${file}:${lineAt(code, index)} reads or sends by itself (${call}): put it into a hook of a .ts file`);
      const drawn = new Set();
      for (const { 1: tag = 'button', index } of code.matchAll(TAG)) {
        drawn.add(tag);
        if (!own[file]?.includes(tag)) wrong.push(`${file}:${lineAt(code, index)} draws a ${tag} of its own: use ${PARTS[tag]} of ${parts}`);
      }
      for (const tag of own[file] ?? []) if (!drawn.has(tag)) wrong.push(`${file} draws no ${tag} any more: take it out of "own"`);
      continue;
    }
    for (const { 1: property, 2: value, index } of code.matchAll(/(?<=[{;]\s*)(-{0,2}[a-z][\w-]*)\s*:([^;{}]*)(?=[;}])/g)) {
      const held = VALUES.find(([name, sign]) => name.test(property) && sign.test(value.replace(/var\(--[^()]*\)/g, '')));
      const place = `${file}:${lineAt(code, index)}`;
      if (COLOR.test(value)) wrong.push(`${place} has a color of its own: name one of ${tokens}`);
      else if (held) wrong.push(`${place} ${property} has a value of its own: use ${held[2]}`);
    }
  }
  const named = new Set([...sources.matchAll(/(--[a-z][\w-]*)['"]?\s*[\]]?\s*[:,]/g)].map(([, name]) => name));
  for (const [file, text] of screens)
    for (const { 1: name, index } of text.matchAll(/var\((--[a-z][\w-]*)/g)) if (!named.has(name) && !/^-/.test(text.slice(index + 4 + name.length))) wrong.push(`${file}:${lineAt(text, index)} names ${name}, which nothing sets`);
  for (const name of new Set([...known.matchAll(/^\s*(--[\w-]+):/gm)].map(([, name]) => name)))
    if (!sources.includes(`var(${name})`) && !sources.includes(`var(${name},`) && !read(sources, name)) wrong.push(`${tokens} ${name} is named by nothing`);
  const blocks = [...known.matchAll(/:root(?:\[data-theme='dark'\]|:not\(\[data-theme\]\)) \{([^}]*)\}/g)].map(([, block]) => block.replace(/\s+/g, ' '));
  if (new Set(blocks).size > 1) wrong.push(`${tokens} has two kinds of dark: that of the device and the chosen one have to be alike`);
  for (const file of copies) {
    if (!files.has(file)) wrong.push(`${file} is gone: take it out of "copies"`);
    for (const [color] of (files.get(file) ?? '').matchAll(/#[0-9a-f]{6}\b/gi)) if (!known.includes(color)) wrong.push(`${file} has ${color}, which is no color of ${tokens} any more`);
  }
  return wrong;
}

/** A drawing asks for its colors by a part of their name: `--sign-${name}`. */
const read = (sources, name) => name.split('-').some((_, at, parts) => at > 2 && sources.includes(`${parts.slice(0, at).join('-')}-\${`));
