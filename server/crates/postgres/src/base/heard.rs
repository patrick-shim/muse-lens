//! When a computer was heard of last, for every question of the database about it.

/// The time, for a row of `library.clients` that the question calls `computer`. An app that rests
/// has no work to tell about, and only its key shows that it still asks the server.
pub(crate) const HEARD_AT: &str =
    "greatest(computer.last_seen_at,(SELECT max(key.last_seen_at) FROM library.clients key
   WHERE key.kind='credential' AND key.client_id=computer.id))";
/// A computer that was heard of since then has its app open, which asks every twenty seconds.
pub(crate) const OPEN_SINCE: &str = "clock_timestamp()-interval '2 minutes'";
