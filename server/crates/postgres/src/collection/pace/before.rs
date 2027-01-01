//! Up to build 203 each login was counted by itself, in a row named by a digest that needs the
//! server's secret. Such rows stay as copies, so that a server of before, if the owner goes back
//! to it, is no less strict. What it counted there is added when this one runs again.
use super::{Kept, written};
use muselens_core::{
    Error, Result,
    base::hours::Hours,
    collection::pace::{Counted, LoginPace, Speed},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use std::collections::BTreeMap;

/// Every login with its lists, which an earlier server keeps in a record of their own, when one
/// of them is not a copy of the record of all. The clock may have been set back since, so only
/// what is written there can tell. The copies beside it hold a wait that the other one may not
/// know.
const APART: &str = "WITH logins AS (SELECT p.id,p.name,p.document,l.document AS lists,
  $1::jsonb IS NULL OR p.document IS DISTINCT FROM $1 OR l.document IS DISTINCT FROM $2 AS differs
  FROM library.settings p
  LEFT JOIN library.settings l ON l.category='pace_lists' AND l.name=p.name AND l.active
  WHERE p.category='pace' AND p.active)
 SELECT name,document,lists FROM logins WHERE EXISTS(SELECT FROM logins WHERE differs) ORDER BY id";
const COPY: &str = "WITH pace AS (INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,active)
  SELECT 'pace',name,1,1,$2,'pace',clock_timestamp(),true FROM (SELECT $1::text AS name
   UNION SELECT name FROM library.settings WHERE category='pace' AND active) logins
   WHERE name IS NOT NULL
  ON CONFLICT(category,name,revision_no) DO UPDATE SET document=EXCLUDED.document RETURNING name)
 INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,active)
 SELECT 'pace_lists',name,1,1,$3,'pace',clock_timestamp(),true FROM pace
 ON CONFLICT(category,name,revision_no) DO UPDATE SET document=EXCLUDED.document";
/// When posts were opened in the last day. The library does not know by which login, and one
/// that was opened and then put off may be here twice.
const POSTS_OPENED: &str = "SELECT floor(extract(epoch FROM at))::bigint FROM library.job_posts
 CROSS JOIN LATERAL (VALUES(inspected_at),(deferred_at)) t(at) WHERE at>clock_timestamp()-interval '25 hours'";

/// Its app names a round from `own` up to `joined` only for a 429 that it met before it could
/// hear of the new count. The first one counts.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct Before {
    pub own: i64,
    pub joined: i64,
}
/// The logins that were counted by themselves since the record of all was written.
pub(super) struct Apart {
    pub paces: Vec<LoginPace>,
    /// The round of each.
    pub rounds: Vec<(String, i64)>,
}
pub(super) async fn counted_apart(
    db: &mut PgConnection,
    stored: Option<&Value>,
    now: i64,
) -> Result<Apart> {
    let apart: Vec<(String, Value, Option<Value>)> = sqlx::query_as(APART)
        .bind(stored.map(|stored| &stored["pace"]))
        .bind(stored.map(|stored| &stored["lists"]))
        .fetch_all(&mut *db)
        .await
        .map_err(crate::database_error)?;
    let mut rounds = Vec::new();
    let mut paces = Vec::new();
    for (name, document, lists) in apart {
        let pace = read(document)?;
        if pace.is_old(now) {
            continue;
        }
        rounds.push((name, pace.round()));
        // Without the record this login was last used with a server up to 0.00.14.
        let mixed = lists.is_none();
        let pace = pace.with(Speed::default(), Hours::off(), read_lists(lists)?);
        paces.push(if mixed {
            let opened = sqlx::query_scalar(POSTS_OPENED)
                .fetch_all(&mut *db)
                .await
                .map_err(crate::database_error)?;
            pace.with_lists_apart(opened)
        } else {
            pace
        });
    }
    Ok(Apart { paces, rounds })
}
/// The logins whose round is a lower one than that of all.
pub(super) fn note_rounds(
    rounds: &mut BTreeMap<String, Before>,
    own: Vec<(String, i64)>,
    joined: i64,
) {
    for (name, own) in own.into_iter().filter(|(_, own)| *own < joined) {
        let known = rounds.entry(name).or_insert(Before { own, joined });
        *known = Before {
            own: own.min(known.own),
            joined,
        };
    }
}
/// A copy for each login, and for the one that asked if it is new.
pub(super) async fn copy(db: &mut PgConnection, login: Option<&str>, kept: &Kept) -> Result<()> {
    sqlx::query(COPY)
        .bind(login)
        .bind(written(&kept.pace)?)
        .bind(written(&kept.lists)?)
        .execute(&mut *db)
        .await
        .map_err(crate::database_error)?;
    Ok(())
}
fn read(document: Value) -> Result<LoginPace> {
    serde_json::from_value::<LoginPace>(document)
        .map_err(|_| Error::broken("The stored pace of this login is invalid."))?
        .checked()
}

fn read_lists(document: Option<Value>) -> Result<Counted> {
    document.map_or_else(
        || Ok(Counted::new()),
        |document| {
            serde_json::from_value::<Counted>(document)
                .ok()
                .filter(|lists| lists.iter().all(|(_, count)| *count > 0))
                .ok_or_else(|| Error::broken("The stored pace of this login is invalid."))
        },
    )
}
