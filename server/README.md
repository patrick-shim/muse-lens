# MuseLens server

Rust server of the suite. It owns profiles, configuration, job scheduling,
deduplication, PostgreSQL metadata and the verified NAS archive. It does not browse
the social platform or judge photos; the apps do that.

| Boundary | Crate |
|---|---|
| Domain rules and wire contracts | `crates/core` |
| Transactions and repositories | `crates/postgres` |
| Client API and web screens (`web/`) | `crates/http` |
| Byte verification, dedupe and archive writer | `crates/media` |
| Operator commands, backup and update | `crates/ops` |
| Release signature | `crates/release` |
| Generated types | `crates/contract-gen` |

Work on the whole archive that needs no computer with the app, such as the check of all photos, is
a chore. The same for all of them are its times, asking for a run, one run at a time, telling where it
stands, giving way to photos of a collection, going on after a stop, the standstill, the audit and the
log of how it ended: `core/src/archive/chores.rs` (times and ends), `postgres/src/archive/chores.rs` (runs and
settings, no table of their own) and `media/src/library/chores.rs` (the trait, and `Going` for long runs).
A new one

- names itself and its modes in a `Named`; one mode only shows what would happen and changes nothing,
- implements `Chore`: what a run does, and its numbers for the log,
- is added to the list in `ArchiveWorker`,
- has its own wire types and routes under `http/src/web_v1` and its command in `cli/src/server`,
  as only these know what it finds.

The app has no part in it. What a run finds is read with defaults for what is missing, and a mode that
this version does not know is left alone, so an older server can follow a newer one. What one statement
answers at once needs no run: `duplicates plan` and `gallery missing` are such previews. No chore holds
a queue of its own for files or captions: it asks for moves with `library.request_move` and for captions
with `library.regenerate_caption`, in portions, and the workers there do the rest.

## Run and operate

Production uses only `compose.unified.yaml`: one backend container with the gateway,
API, administration and archive worker. Copy `env.example` to an owner-only `.env`;
secrets belong in owner-only files. Setup, backup, database activation and automatic
updates are in [operations](operations/README.md).

## Test

`bash ../scripts/check-server.sh` runs everything below and more, in about 12 minutes, and
names what failed. A server goes home only from a commit where all of it passed.

`bash tests/compact-library.sh` runs against a disposable PostgreSQL container with
generated records and no photo archive. It needs Node and an already pulled
`postgres:18.4-bookworm` image. Its modes are the `--…` branches in the script. Never use
production endpoints, credentials, mounts or records for tests.

## Documents

- [SPECS](SPECS.md): requirements, invariants and schema.
- [PROMISES](PROMISES.md): what must be true of the records, and what keeps it.
- [API](API.md) and `contracts/`: routes and wire schemas.

Licensed under [AGPL-3.0](LICENSE), like the whole repository.
