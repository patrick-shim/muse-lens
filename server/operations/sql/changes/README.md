# Changes of the database between releases

A release whose schema differs from the published one before it needs two scripts here,
there and back. Their names are the first sixteen characters of both identities
(`crates/postgres/sql/compact/identity.sha256`, before and after):

    <before>-<after>.sql
    <after>-<before>.sql

`release.yml` refuses to publish without them. The updater runs them only after the owner
agreed on the screen, with the server stopped and a fresh backup. Each script is one
transaction, writes the identity that it leads to into `library.settings` (id -3), and is
given `export_file` by the updater. The last pair before this folder,
`operations/sql/library-18.sql` and `library-17.sql` in the history of 0.00.12, shows the form.
`tests/server-update.sh` exercises both directions.
