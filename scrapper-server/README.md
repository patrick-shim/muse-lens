# Scrapper server

Rust server of the suite. It owns profiles, configuration, job scheduling,
deduplication, PostgreSQL metadata and the verified NAS archive. It does not browse
Instagram or judge photos; the apps do that.

| Boundary | Crate |
|---|---|
| Domain rules and wire contracts | `crates/core` |
| Transactions and repositories | `crates/postgres` |
| Client API and web screens (`web/`) | `crates/http` |
| Byte verification, dedupe and archive writer | `crates/media` |
| Operator commands, backup and update | `crates/ops` |
| Release signature | `crates/release` |
| Generated types | `crates/contract-gen` |

## Run and operate

Production uses only `compose.unified.yaml`: one backend container with the gateway,
API, administration and archive worker. Copy `env.example` to an owner-only `.env`;
secrets belong in owner-only files. Setup, backup, database activation and automatic
updates are in [operations](operations/README.md).

## Test

`bash tests/compact-library.sh` runs against a disposable PostgreSQL container with
generated records and no photo archive. It needs Node and an already pulled
`postgres:18.4-bookworm` image. Its modes are the `--…` branches in the script. Never use
production endpoints, credentials, mounts or records for tests.

## Documents

- [SPECS](SPECS.md): requirements, invariants and schema.
- [API](API.md) and `contracts/`: routes and wire schemas.

Licensed under [AGPL-3.0](LICENSE), like the whole repository.
