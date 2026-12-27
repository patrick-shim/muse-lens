//! What this computer remembers about the photos it tried, in `status.sqlite3`.
use super::*;
use rusqlite::{Connection, OptionalExtension, params};
use scrapper_client_engine::captions::ladder::Past;
use scrapper_core::training::{COMPACT_REVISION, PAIR_REVISION, REVISION};

/// The server lends a photo for six minutes. After seven an unanswered result is lost for sure.
const LENT: i64 = 420;
const DAY: i64 = 86_400;

/// A photo that nobody here can write a caption for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GivenUp {
    pub id: i64,
    pub sha256: Option<String>,
    pub reason: String,
    /// The last text that was refused.
    pub text: String,
    pub at: i64,
}

pub(crate) struct History {
    db: Connection,
    client: Uuid,
    archive: Uuid,
}
impl History {
    pub fn open(dir: &Path, client: Uuid, archive: Uuid) -> Result<Self> {
        let private = Directory::open(dir, false)?;
        private.private()?;
        drop(private.open_file("status.sqlite3".as_ref(), true, true)?);
        let db = Connection::open_with_flags(
            dir.join("status.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        private.verify()?;
        Self::on(db, client, archive)
    }
    pub fn on(db: Connection, client: Uuid, archive: Uuid) -> Result<Self> {
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;
      CREATE TABLE IF NOT EXISTS person_checks(archive TEXT NOT NULL,policy TEXT NOT NULL,file_id INTEGER NOT NULL,outcome TEXT NOT NULL CHECK(outcome IN ('human','no_human','error')),PRIMARY KEY(archive,policy,file_id)) STRICT;
      CREATE TABLE IF NOT EXISTS paid_pending(archive TEXT,file_id INTEGER,PRIMARY KEY(archive,file_id)) STRICT;
      CREATE TABLE IF NOT EXISTS speed(route TEXT PRIMARY KEY,n INTEGER,first_ms INTEGER,rest_ms INTEGER,measured INTEGER) STRICT;
      CREATE TABLE IF NOT EXISTS timing(scope TEXT,file_id INTEGER,wall_ms INTEGER NOT NULL,eval_ms INTEGER,clip_tokens INTEGER NOT NULL,PRIMARY KEY(scope,file_id)) STRICT;
      CREATE TABLE IF NOT EXISTS attempts(scope TEXT,file_id INTEGER,tries INTEGER NOT NULL,due INTEGER NOT NULL,state TEXT NOT NULL,PRIMARY KEY(scope,file_id)) STRICT;
      CREATE TABLE IF NOT EXISTS given_up(archive TEXT NOT NULL,file_id INTEGER NOT NULL,sha256 TEXT,reason TEXT NOT NULL,text TEXT NOT NULL,at INTEGER NOT NULL,seen INTEGER NOT NULL,PRIMARY KEY(archive,file_id)) STRICT;")?;
        Ok(Self {
            db,
            client,
            archive,
        })
    }
    /// Captions of this computer that the server has.
    pub fn written(&self) -> Result<i64> {
        Ok(self
            .db
            .query_row("SELECT count(*) FROM timing", [], |r| r.get(0))?)
    }

    fn model(&self, digest: &str, recipe: Recipe) -> String {
        let revision = match recipe {
            Recipe::Original => REVISION,
            Recipe::Compact => COMPACT_REVISION,
            Recipe::Pair => PAIR_REVISION,
        };
        format!("{}/{}/{digest}/{revision}", self.client, self.archive)
    }
    fn state(&self, scope: &str, id: i64) -> Result<Option<(String, i64, i64)>> {
        Ok(self
            .db
            .query_row(
                "SELECT state,tries,due FROM attempts WHERE scope=?1 AND file_id=?2",
                params![scope, id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?)
    }
    fn write(&self, scope: &str, id: i64, state: &str, cost: i64, due: i64) -> Result<()> {
        self.db.execute("INSERT INTO attempts VALUES(?1,?2,?3,?4,?5) ON CONFLICT(scope,file_id) DO UPDATE SET tries=tries+excluded.tries,due=excluded.due,state=excluded.state",params![scope,id,cost,due,state])?;
        Ok(())
    }

    /// What became of one recipe of one model for this photo.
    pub fn past(&self, digest: &str, recipe: Recipe, id: i64) -> Result<Option<Past>> {
        Ok(self
            .state(&self.model(digest, recipe), id)?
            .and_then(|(state, tries, due)| match state.as_str() {
                // The caption is no longer there, or an earlier version wrote here what was
                // not about the model.
                "saved" | "no_human" | "unavailable" | "analysis_error" => None,
                "format" => Some(Past::Refused),
                state if state.starts_with("format_") => Some(Past::Refused),
                state => Some(Past::Failed {
                    tries,
                    due,
                    sent: state != "not_sent",
                }),
            }))
    }
    /// The model is asked now. Whatever ends this program, the try counts.
    pub fn asks(&self, digest: &str, recipe: Recipe, id: i64, now: i64) -> Result<()> {
        self.write(&self.model(digest, recipe), id, "inference", 1, now + LENT)
    }
    pub fn came_to(
        &self,
        digest: &str,
        recipe: Recipe,
        id: i64,
        state: &str,
        now: i64,
    ) -> Result<()> {
        self.write(&self.model(digest, recipe), id, state, 0, now + LENT)
    }
    /// Why the last model wrote no caption.
    pub fn last_reason(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT state FROM attempts WHERE file_id=?1 AND scope LIKE ?2
                   AND state NOT IN ('saved','no_human','unavailable','analysis_error') ORDER BY due DESC LIMIT 1",
                params![id, format!("{}/{}/%", self.client, self.archive)],
                |r| r.get(0),
            )
            .optional()?)
    }

    fn photo(&self) -> String {
        format!("photo/{}", self.archive)
    }
    /// It is about the photo and not about a model: its file could not be read, or the person
    /// check failed. Three failures of the check cost it a day, a missing file does at once.
    pub fn photo_failed(&self, id: i64, state: &str, now: i64) -> Result<bool> {
        let before = self
            .state(&self.photo(), id)?
            .map_or(0, |(_, tries, _)| tries);
        let rests = state == "unavailable" || before >= 2;
        let due = now + if rests { DAY } else { LENT };
        self.write(&self.photo(), id, state, 1, due)?;
        Ok(rests)
    }
    pub fn photo_works(&self, id: i64) -> Result<()> {
        self.db.execute(
            "DELETE FROM attempts WHERE scope=?1 AND file_id=?2",
            params![self.photo(), id],
        )?;
        Ok(())
    }
    /// Why the photo itself has to wait, and whether that is for a day.
    pub fn photo_waits(&self, id: i64, now: i64) -> Result<Option<(String, bool)>> {
        Ok(self
            .state(&self.photo(), id)?
            .filter(|(_, _, due)| now < *due)
            .map(|(state, tries, _)| {
                let rests = state == "unavailable" || tries >= 3;
                (state, rests)
            }))
    }

    pub fn shows_nobody(&self, policy: &str, id: i64) -> Result<bool> {
        Ok(self.db.query_row("SELECT EXISTS(SELECT 1 FROM person_checks WHERE archive=?1 AND policy=?2 AND file_id=?3 AND outcome='no_human')",params![self.archive.to_string(),policy,id],|r|r.get(0))?)
    }
    pub fn judged(&self, policy: &str, id: i64, outcome: &str) -> Result<()> {
        self.db.execute("INSERT INTO person_checks(archive,policy,file_id,outcome) VALUES(?1,?2,?3,?4) ON CONFLICT(archive,policy,file_id) DO UPDATE SET outcome=excluded.outcome",params![self.archive.to_string(),policy,id,outcome])?;
        Ok(())
    }

    /// Set before a caption is sent. The answer of the server ends it.
    pub fn sends(&self, id: i64) -> Result<()> {
        self.db.execute(
            "INSERT INTO paid_pending VALUES(?1,?2) ON CONFLICT DO NOTHING",
            params![self.archive.to_string(), id],
        )?;
        Ok(())
    }
    pub fn answered(&self, id: i64) -> Result<()> {
        self.db.execute(
            "DELETE FROM paid_pending WHERE archive=?1 AND file_id=?2",
            params![self.archive.to_string(), id],
        )?;
        Ok(())
    }
    /// A caption was sent and nobody knows whether it arrived. Once the claim has ended and the
    /// server still offers the photo, it did not.
    pub fn unanswered(&self, id: i64, now: i64) -> Result<bool> {
        let sent: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM paid_pending WHERE archive=?1 AND file_id=?2)",
            params![self.archive.to_string(), id],
            |r| r.get(0),
        )?;
        if !sent {
            return Ok(false);
        }
        let until: Option<i64> = self.db.query_row(
            "SELECT max(due) FROM attempts WHERE file_id=?1 AND scope LIKE ?2",
            params![id, format!("{}/{}/%", self.client, self.archive)],
            |r| r.get(0),
        )?;
        if until.is_some_and(|until| now < until) {
            return Ok(true);
        }
        self.answered(id)?;
        Ok(false)
    }

    /// The server has the caption.
    pub fn saved(&self, digest: &str, recipe: Recipe, id: i64, took: Took, now: i64) -> Result<()> {
        self.came_to(digest, recipe, id, "saved", now)?;
        self.db.execute(
            "INSERT OR REPLACE INTO timing VALUES(?1,?2,?3,?4,?5)",
            params![
                self.model(digest, recipe),
                id,
                took.whole_ms,
                took.model_ms,
                took.clip_tokens
            ],
        )?;
        self.answered(id)?;
        self.not_given_up(id)
    }
    pub fn measured(&self, route: &str, ms: u64, now: i64) -> Result<()> {
        self.db.execute("INSERT INTO speed VALUES(?1,1,?2,0,?3) ON CONFLICT(route) DO UPDATE SET n=n+1,rest_ms=rest_ms+excluded.first_ms,measured=excluded.measured",params![route,ms,now])?;
        Ok(())
    }
    pub fn speed(&self, route: &str) -> Result<Option<Value>> {
        Ok(self.db.query_row("SELECT n,first_ms,rest_ms,measured FROM speed WHERE route=?1",[route],|r|Ok(json!({"count":r.get::<_,i64>(0)?,"first":r.get::<_,i64>(1)?,"rest":r.get::<_,i64>(2)?,"at":r.get::<_,i64>(3)?}))).optional()?)
    }

    /// True when the owner does not know it yet. `pass` says when it was seen last.
    pub fn give_up(&self, photo: &GivenUp, pass: i64) -> Result<bool> {
        let known: Option<String> = self
            .db
            .query_row(
                "SELECT reason FROM given_up WHERE archive=?1 AND file_id=?2",
                params![self.archive.to_string(), photo.id],
                |r| r.get(0),
            )
            .optional()?;
        self.db.execute(
            "INSERT INTO given_up VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(archive,file_id) DO UPDATE SET
               sha256=coalesce(excluded.sha256,sha256),reason=excluded.reason,seen=excluded.seen,
               text=CASE WHEN excluded.text='' THEN text ELSE excluded.text END",
            params![self.archive.to_string(), photo.id, photo.sha256, photo.reason, photo.text, photo.at, pass],
        )?;
        Ok(known.as_ref() != Some(&photo.reason))
    }
    /// Nothing is new about it, but this pass met it.
    pub fn met(&self, id: i64, pass: i64) -> Result<()> {
        self.db.execute(
            "UPDATE given_up SET seen=?3 WHERE archive=?1 AND file_id=?2",
            params![self.archive.to_string(), id, pass],
        )?;
        Ok(())
    }
    pub fn not_given_up(&self, id: i64) -> Result<()> {
        self.db.execute(
            "DELETE FROM given_up WHERE archive=?1 AND file_id=?2",
            params![self.archive.to_string(), id],
        )?;
        Ok(())
    }
    /// Those that this whole pass did not meet have a caption by now, or are gone.
    pub fn end_pass(&self, pass: i64) -> Result<()> {
        self.db.execute(
            "DELETE FROM given_up WHERE archive=?1 AND seen<>?2",
            params![self.archive.to_string(), pass],
        )?;
        Ok(())
    }
    /// The latest ones first, and how many there are.
    pub fn given_up(&self, most: usize) -> Result<(Vec<GivenUp>, i64)> {
        let archive = self.archive.to_string();
        let mut query = self.db.prepare(
            "SELECT file_id,sha256,reason,text,at FROM given_up WHERE archive=?1 ORDER BY at DESC,file_id DESC LIMIT ?2",
        )?;
        let list = query
            .query_map(params![archive, i64::try_from(most)?], |r| {
                Ok(GivenUp {
                    id: r.get(0)?,
                    sha256: r.get(1)?,
                    reason: r.get(2)?,
                    text: r.get(3)?,
                    at: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        let all = self.db.query_row(
            "SELECT count(*) FROM given_up WHERE archive=?1",
            [archive],
            |r| r.get(0),
        )?;
        Ok((list, all))
    }
    /// The owner wants these tried again, or all that were given up. Says how many.
    pub fn forget(&self, ids: Option<&[i64]>) -> Result<usize> {
        let archive = self.archive.to_string();
        let all: Vec<i64>;
        let ids = match ids {
            Some(ids) => ids,
            None => {
                let mut query = self
                    .db
                    .prepare("SELECT file_id FROM given_up WHERE archive=?1")?;
                all = query
                    .query_map([&archive], |r| r.get(0))?
                    .collect::<std::result::Result<_, _>>()?;
                &all
            }
        };
        let change = self.db.unchecked_transaction()?;
        for id in ids {
            // A caption that is on its way is waited for all the same.
            self.db.execute(
                "DELETE FROM attempts WHERE file_id=?1 AND (scope LIKE ?2 OR scope=?3)
                   AND NOT EXISTS(SELECT 1 FROM paid_pending WHERE archive=?4 AND file_id=?1)",
                params![
                    id,
                    format!("{}/{}/%", self.client, self.archive),
                    self.photo(),
                    archive
                ],
            )?;
            self.not_given_up(*id)?;
        }
        change.commit()?;
        Ok(ids.len())
    }
}
pub(crate) struct Took {
    pub whole_ms: i64,
    pub model_ms: Option<u64>,
    pub clip_tokens: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history() -> History {
        let db = Connection::open_in_memory().unwrap();
        History::on(db, Uuid::from_u128(1), Uuid::from_u128(2)).unwrap()
    }
    const MODEL: &str = "digest";
    const FIRST: Recipe = Recipe::Original;

    #[test]
    fn what_an_earlier_version_wrote_is_understood() {
        let h = history();
        let past = |state: &str| {
            h.came_to(MODEL, FIRST, 1, state, 0).unwrap();
            h.past(MODEL, FIRST, 1).unwrap()
        };
        for state in ["format", "format_long", "format_initial"] {
            assert_eq!(past(state), Some(Past::Refused), "{state}");
        }
        for state in [
            "model",
            "incompatible",
            "inference",
            "unconfirmed",
            "not_sent",
        ] {
            let failed = Some(Past::Failed {
                tries: 0,
                due: 420,
                sent: state != "not_sent",
            });
            assert_eq!(past(state), failed, "{state}");
        }
        for state in ["saved", "unavailable", "no_human", "analysis_error"] {
            assert_eq!(past(state), None, "{state}");
        }
        assert_eq!(h.past(MODEL, Recipe::Pair, 1).unwrap(), None);
        assert_eq!(h.past("other", FIRST, 1).unwrap(), None);
    }
    #[test]
    fn a_sent_caption_without_an_answer_is_waited_for_and_then_lost() {
        let h = history();
        h.asks(MODEL, FIRST, 1, 0).unwrap();
        h.sends(1).unwrap();
        assert!(h.unanswered(1, 419).unwrap());
        assert!(!h.unanswered(2, 419).unwrap());
        // Asking for another try does not end it either.
        h.forget(Some(&[1])).unwrap();
        assert!(h.unanswered(1, 419).unwrap());
        assert!(!h.unanswered(1, 420).unwrap());
        // It is over for good, and the lost try has been counted.
        assert!(!h.unanswered(1, 0).unwrap());
        assert_eq!(
            h.past(MODEL, FIRST, 1).unwrap(),
            Some(Past::Failed {
                tries: 1,
                due: 420,
                sent: true
            })
        );
    }
    #[test]
    fn a_failed_check_rests_after_three_times_and_a_missing_file_at_once() {
        let h = history();
        for (now, rests) in [(0, false), (420, false), (840, true)] {
            assert_eq!(h.photo_waits(1, now).unwrap(), None);
            assert_eq!(h.photo_failed(1, "analysis_error", now).unwrap(), rests);
        }
        let rests = Some(("analysis_error".into(), true));
        assert_eq!(h.photo_waits(1, 840 + DAY - 1).unwrap(), rests);
        assert_eq!(h.photo_waits(1, 840 + DAY).unwrap(), None);
        h.photo_works(1).unwrap();
        assert_eq!(h.photo_waits(1, 841).unwrap(), None);
        assert!(h.photo_failed(2, "unavailable", 0).unwrap());
    }
    #[test]
    fn nobody_in_a_photo_is_known_only_for_the_same_check() {
        let h = history();
        for state in ["human", "error", "no_human"] {
            h.judged("p", 1, state).unwrap();
            assert_eq!(h.shows_nobody("p", 1).unwrap(), state == "no_human");
        }
        assert!(!h.shows_nobody("other", 1).unwrap());
        assert!(!h.shows_nobody("p", 2).unwrap());
    }
    #[test]
    fn given_up_photos_are_listed_until_they_are_written_or_tried_again() {
        let h = history();
        let photo = |id, reason: &str| GivenUp {
            id,
            sha256: None,
            reason: reason.into(),
            text: String::new(),
            at: id,
        };
        let mut long = photo(1, "format_long");
        (long.sha256, long.text) = (Some("a".into()), "Refused text".into());
        assert!(h.give_up(&long, 1).unwrap());
        // The same news again keeps what is known, a new reason is news.
        assert!(!h.give_up(&photo(1, "format_long"), 2).unwrap());
        assert_eq!(h.given_up(9).unwrap(), (vec![long], 1));
        assert!(h.give_up(&photo(1, "model"), 2).unwrap());
        for id in [2, 3] {
            h.give_up(&photo(id, "model"), 2).unwrap();
        }
        let (list, all) = h.given_up(2).unwrap();
        assert_eq!((list[0].id, list[1].id, all), (3, 2, 3));
        h.met(3, 3).unwrap();
        h.end_pass(3).unwrap();
        assert_eq!(h.given_up(9).unwrap().1, 1);
        h.came_to(MODEL, FIRST, 3, "format_long", 0).unwrap();
        assert_eq!(h.last_reason(3).unwrap().as_deref(), Some("format_long"));
        assert_eq!(h.forget(None).unwrap(), 1);
        assert_eq!(h.past(MODEL, FIRST, 3).unwrap(), None);
        assert_eq!(h.given_up(9).unwrap(), (vec![], 0));
    }
}
