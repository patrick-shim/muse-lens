// Drawn people and things. The gallery never shows a real person.
const HAIR = ['#1d1a22', '#38221c', '#6a3a22', '#b79a72', '#5a1a2c'];
const SKIN = ['#f3cdb4', '#eabd9c', '#f7d9c6', '#d9a27c'];
const TOP = ['#d83a3f', '#4d74a8', '#f3bf3d', '#7c8159', '#ef9db4', '#2b9a96'];
const BACK = ['#d9c8b2', '#ffb08a', '#2a2550', '#8fbf6a', '#c5a6ee', '#a8683e', '#7fb2ea'];

const uri = (body: string) =>
  `data:image/svg+xml,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 400" preserveAspectRatio="xMidYMin slice">${body}</svg>`,
  )}`;
const pick = (list: readonly string[], n: number) => list[n % list.length] ?? '';

export function person(seed: number) {
  const hair = pick(HAIR, seed);
  return uri(
    `<rect width="300" height="400" fill="${pick(BACK, seed * 3 + 1)}"/>
    <path d="M94 146C86 60 214 60 206 146C214 220 200 270 204 300H96C100 270 86 220 94 146Z" fill="${hair}"/>
    <path d="M40 400C42 296 74 262 126 246H174C226 262 258 296 260 400Z" fill="${pick(TOP, seed * 5 + 2)}"/>
    <path d="M130 196H170V250C160 266 140 266 130 250Z" fill="${pick(SKIN, seed)}"/>
    <ellipse cx="150" cy="150" rx="44" ry="62" fill="${pick(SKIN, seed)}"/>
    <path d="M104 150C98 70 202 70 196 150C180 108 130 130 104 150Z" fill="${hair}"/>
    <g fill="none" stroke="#38221c" stroke-width="3" stroke-linecap="round"><path d="M122 154q9 6 18 0M161 154q9 6 18 0"/></g>
    <path d="M139 186q11 8 22 0" stroke="#c2435a" stroke-width="5" fill="none" stroke-linecap="round"/>`,
  );
}

export const thing = () =>
  uri(
    '<rect width="300" height="400" fill="#9fd0ee"/><path d="M-10 270L90 120L160 220L220 150L320 290V410H-10Z" fill="#5c7fa6"/><path d="M-10 320C80 270 200 330 320 290V410H-10Z" fill="#3f7a55"/><circle cx="228" cy="84" r="26" fill="#fff3c2"/>',
  );

export const logo = `data:image/svg+xml,${encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><defs><linearGradient id="g" x2="1" y2="1"><stop stop-color="#3b4bff"/><stop offset=".55" stop-color="#ff2b92"/><stop offset="1" stop-color="#ff9a3d"/></linearGradient></defs><rect width="32" height="32" rx="8" fill="url(#g)"/><rect x="8" y="9" width="16" height="13" rx="3" fill="none" stroke="#fff" stroke-width="2"/></svg>',
)}`;
