# Changes of the database between releases

Every new schema needs two scripts here, to and from the one before it. A release may be several
schemas ahead of the published one: the updater, `scripts/publish.sh` and `scripts/try-server.sh`
all take the shortest way over these scripts, so the older ones stay. Their names are the first sixteen characters of both identities
(`crates/postgres/sql/compact/identity.sha256`, before and after):

    <before>-<after>.sql
    <after>-<before>.sql

`release.yml` refuses to publish without a way there and back, and a test looks for one from every
schema in `release.json`. The updater runs them only after the owner
agreed on the screen, with the server stopped and a fresh backup. Each script is one
transaction, writes the identity that it leads to into `library.settings` (id -3), and is
given `export_file` by the updater. The last pair before this folder,
`operations/sql/library-18.sql` and `library-17.sql` in the history of 0.00.12, shows the form.
`server/tests/server-update.sh` exercises both directions.
