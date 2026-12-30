# Server screens

All that the server shows in a browser: collections, profiles, gallery, cleanup, computers,
settings and the records, under `/app`. One frame (`src/frame`) holds the menu, the way back and the search.
React on the parts of `../../ui`. The home address opens every screen, the outside address those that
SPECS.md names in "Where each screen can be opened".

`src/pages.css` is the look of the pages that the server writes itself: signing in, setting up the
database and waiting for it (`crates/http/templates`).

```sh
npm ci
npm run build     # writes dist/, which the server compiles in
npm test          # types, browser tests of dist/ against a stand-in server, dist is current
npm run pictures  # phone and desktop, light and dark, into out/pictures
```

`dist/` is committed, so the server and its image build without Node. After changing a
source here or in `ui`, run `npm run build` and commit `dist/` with it. CI fails
when they differ.

The server side is `crates/http/src/web_v1/`: `pages.rs` serves `dist/`, the other files
answer `/web/v1`. A new screen path is added there, in `EVERY_ROUTE` of `base/routers.rs`,
in `SCREENS` of `base/pages.rs`, which signing in and the waiting page share, and in the menu of `src/frame`.

Texts are English in the code, and the Korean is in `src/words/ko.json`.
