# scrapper-ui

The parts, colors and words that the server pages (`scrapper-server/web`, W2) and the
desktop app (`scrapper-clients/desktop`, C5) share. Source only: the program that uses it
bundles it. It follows UI mockups v1.

```sh
npm ci
npm test          # type check, gallery build, browser and word tests
npm run pictures  # light and dark, 1600 and 390 px, into out/pictures
```

`out/gallery/index.html?s=collect|profiles|progress|captions|settings&t=light|dark` shows
every part with drawn people and invented names. Never put a real photo or account in it.

## Using it

```tsx
import 'scrapper-ui/font.css';
import 'scrapper-ui/styles.css';
import { AppBar, Page, ProfileRow, applyTheme, situation } from 'scrapper-ui';
```

- Add `"scrapper-ui": "file:<path>"` to `package.json`. The path leads out of the program,
  so give esbuild one React of the program:
  `alias: { react: resolve('node_modules/react'), 'react-dom': resolve('node_modules/react-dom') }`.
- TypeScript needs `"moduleResolution": "Bundler"`. For the types of React inside this
  folder add `"paths": { "react": ["./node_modules/@types/react"], "react/*": ["./node_modules/@types/react/*"] }`.
- The bundler copies the font files: `loader: { '.woff2': 'file' }`. Pages need
  `font-src 'self'`, `style-src 'self'` and `img-src 'self' data:` at most.
- `AppBar window="mac" | "windows"` leaves room for the window buttons. Leave it out on
  server pages.

## Rules

- The gradient (`--live`) is only for what is going on now.
- Pages that open outside the home network show no photos: give `ProfileRow` no `photos`
  there, and no `Pipeline`.
- A screen never shows a code. Use `situation()` for why work waits and
  `requestProblem(code)` for a refused request. The words are in
  `scrapper-server/crates/core/src/situations.rs`, for the command line as well: add them
  there and run `scrapper-contract-gen`.
- Unknown is not zero: leave `value` or `seconds` out.
- `requestProblem` knows `unauthorized` and `invalid_csrf` as an ended session. S8 uses one of
  the known codes or adds its words there.
- Keep a `Dialog` mounted and change `open`, so the focus returns.
- A target is at least 44 px on a touch or narrow screen.
- Motion shows what changed and stops with `prefers-reduced-motion`.

## Not here yet

Parts only the gallery, scanner and duplicate screens need (milestone 2), and the row of
photos where the owner drags the person line (after T5 and policy 3).

Icons: Lucide, ISC (`LICENSE-LUCIDE`). Font: Wanted Sans, SIL OFL 1.1.
