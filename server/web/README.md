# Server screens

Profile management and progress under `/app`, on both the home and the outside address, and
the gallery (`src/gallery`) and the cleanup with its trash and the check of the NAS (`src/cleanup`) at home only (SPECS.md "Where each screen can be opened"). React
on the parts of `../../ui`. No other screen shows a photo.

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
answer `/web/v1`. A new screen path is added there, in `EVERY_ROUTE` of `routers.rs`, in
the list of screens that signing in returns to (`web.rs`) and in the waiting page
(`startup/waiting.rs`).

Not here yet (W3): settings.
