//! Which profiles each computer collects from by itself, and whether their turn has come. The
//! rules are in `muselens_core::collection::chosen`. All of them are one record, so that no two computers get
//! the same profile, and what was collected is read from the jobs.
use crate::{base::heard::HEARD_AT, database_error};
use muselens_core::{
    Error, Result,
    base::refusals::Refusal,
    collection::chosen::{
        AWAY, ChosenStore, Facts, Held, Known, LATE, Leaves, MOST, Others, Picks, Plan, Plans,
        SETS, Turn,
    },
    contracts::{
        Timestamp,
        chosen::{
            Chosen, ChosenChange, ChosenElsewhere, ChosenLeft, ChosenNow, ChosenOfComputer,
            ChosenPassed, ChosenPicked, ChosenProfile,
        },
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use uuid::Uuid;

/// For the time of one question or change.
pub(super) const LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended('muselens.chosen',0))";
const READ: &str =
    "SELECT document FROM library.settings WHERE category='chosen' AND name=$1 AND active";
const SAVE: &str = "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,activated_at,activated_by,active)
 VALUES('chosen',$1,1,1,$2,$3,clock_timestamp(),clock_timestamp(),$3,true)
 ON CONFLICT(category,name,revision_no) DO UPDATE SET document=EXCLUDED.document,activated_at=EXCLUDED.activated_at,activated_by=EXCLUDED.activated_by";
const PROFILES: &str = concat!(
    include_str!("../../sql/compact/posts/left_to_next.sql"),
    include_str!("../../sql/compact/chosen/profiles.sql")
);
const CONNECTED: &str = "SELECT EXISTS(SELECT FROM library.clients WHERE id=$1 AND kind='desktop' AND enabled AND revoked_at IS NULL)";

const TAKEN: &str =
    "SELECT EXISTS(SELECT FROM library.jobs JOIN library.campaigns ON campaigns.id=jobs.campaign_id
 WHERE jobs.state IN ('leased','running','processing') AND campaigns.profile_username IS NULL)";

/// Whoever looks at the archive says that it is there. A longer silence was a break.
const BREAK: i64 = 3_600;
/// So often has it to be said.
pub const SAID_EVERY: Duration = Duration::from_secs(600);

/// Since when the server and its archive have been there, and when that was last seen.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct There {
    since: i64,
    seen: i64,
}
impl There {
    fn now(self, now: i64) -> Self {
        let broke = self.since == 0 || now - self.seen > BREAK || self.since > now;
        Self {
            since: if broke { now } else { self.since },
            seen: now,
        }
    }
}

pub(super) async fn read<T: DeserializeOwned + Default>(
    db: &mut PgConnection,
    name: &str,
) -> Result<T> {
    let stored: Option<serde_json::Value> = sqlx::query_scalar(READ)
        .bind(name)
        .fetch_optional(db)
        .await
        .map_err(database_error)?;
    stored.map_or_else(
        || Ok(T::default()),
        |stored| {
            serde_json::from_value(stored)
                .map_err(|_| Error::broken("The stored choice of profiles is invalid."))
        },
    )
}
pub(super) async fn save(
    db: &mut PgConnection,
    name: &str,
    value: &impl Serialize,
    by: &str,
) -> Result<()> {
    let document = serde_json::to_value(value)
        .map_err(|_| Error::internal("The choice of profiles could not be encoded."))?;
    sqlx::query(SAVE)
        .bind(name)
        .bind(document)
        .bind(by)
        .execute(db)
        .await
        .map_err(database_error)?;
    Ok(())
}

struct Computer {
    name: String,
    removed: bool,
    /// When it was heard of last, if ever, and since when it is known.
    seen: Option<i64>,
    since: i64,
}
impl Computer {
    fn quiet(&self, now: i64) -> i64 {
        now - self.seen.unwrap_or(self.since)
    }
}
/// Everything that is known at one moment, with the turns that are over ended.
struct Now {
    at: i64,
    there: i64,
    plans: Plans,
    /// What was stored of them.
    stored: Plans,
    picks: Picks,
    facts: Facts,
    names: BTreeMap<i64, String>,
    computers: BTreeMap<Uuid, Computer>,
    /// The profiles that the server drew, each with its computer. Nothing: it does not draw.
    drawn: Option<BTreeMap<i64, Uuid>>,
}
impl Now {
    /// `also`: profiles that are about to be chosen.
    async fn read(db: &mut Transaction<'_, Postgres>, also: &[i64]) -> Result<Self> {
        sqlx::query(LOCK)
            .execute(&mut **db)
            .await
            .map_err(database_error)?;
        let at = crate::collection::pace::clock(&mut **db).await?;
        let stored: Plans = read(db, "plans").await?;
        let there: There = read(db, "there").await?;
        let mut picks: Picks = read(db, "picks").await?;
        picks.settle(at);
        let rota = super::rota::or_off(db).await?;
        let drawn = rota.on.then(|| rota.held(None, at));
        // While the server drew, no set could begin. Nobody was late then.
        let there = there.now(at).since.max(rota.since.min(at));
        let mut of: BTreeMap<i64, Uuid> = also.iter().map(|id| (*id, Uuid::nil())).collect();
        for (computer, plan) in stored.all() {
            of.extend(plan.profiles.iter().map(|id| (*id, computer)));
        }
        for id in picks.0.values().flat_map(|pick| &pick.profiles) {
            of.entry(*id).or_insert(Uuid::nil());
        }
        let (ids, owners): (Vec<i64>, Vec<Uuid>) = of.into_iter().unzip();
        let mut now = Self {
            at,
            there,
            plans: stored.clone(),
            stored,
            picks,
            facts: Facts::new(),
            names: BTreeMap::new(),
            computers: BTreeMap::new(),
            drawn,
        };
        for row in sqlx::query(PROFILES)
            .bind(&ids)
            .bind(&owners)
            .fetch_all(&mut **db)
            .await
            .map_err(database_error)?
        {
            let id = row.get("id");
            let known = Known {
                on: row.get("on"),
                done: row.get("done"),
                worked: row.get("worked"),
            };
            now.facts.insert(id, known);
            now.names.insert(id, row.get("username"));
        }
        let drawn = now.drawn.iter().flat_map(BTreeMap::values);
        let ids = now.plans.0.keys().chain(now.picks.0.keys()).chain(drawn);
        let ids: Vec<Uuid> = ids.copied().collect();
        let computers = format!(
            "SELECT id,name,revoked_at IS NOT NULL OR NOT enabled AS removed,
               extract(epoch FROM {HEARD_AT})::bigint AS seen,extract(epoch FROM created_at)::bigint AS since
             FROM library.clients computer WHERE id=ANY($1)"
        );
        for row in sqlx::query(&computers)
            .bind(&ids)
            .fetch_all(&mut **db)
            .await
            .map_err(database_error)?
        {
            let computer = Computer {
                name: row.get("name"),
                removed: row.get("removed"),
                seen: row.get("seen"),
                since: row.get("since"),
            };
            now.computers.insert(row.get("id"), computer);
        }
        now.settle();
        Ok(now)
    }
    fn settle(&mut self) {
        self.plans.settle(&self.facts, self.at);
    }
    fn removed(&self) -> BTreeSet<Uuid> {
        let gone = |id: &&Uuid| {
            self.computers
                .get(id)
                .is_none_or(|computer| computer.removed)
        };
        let known = self.plans.0.keys().chain(self.picks.0.keys());
        known.filter(gone).copied().collect()
    }
    fn away(&self, computer: Uuid) -> bool {
        self.computers
            .get(&computer)
            .is_none_or(|one| one.removed || one.quiet(self.at) >= AWAY)
    }
    fn username(&self, id: i64) -> String {
        self.names.get(&id).cloned().unwrap_or_default()
    }
    async fn save(&self, db: &mut Transaction<'_, Postgres>, by: &str) -> Result<()> {
        if self.plans != self.stored {
            save(db, "plans", &self.plans, by).await?;
        }
        Ok(())
    }

    /// While the server draws the profiles, the sets stay as they are and none begins.
    fn turn(&self, computer: Uuid, plan: &Plan) -> Turn {
        if self.drawn.is_some() {
            return Turn::default();
        }
        let worked = self.plans.worked(computer, &self.facts);
        plan.turn(&self.facts, self.at, self.there, worked)
    }
    fn elsewhere(&self, held: Vec<Held>, asks: Uuid) -> Vec<ChosenElsewhere> {
        let one = |held: Held| ChosenElsewhere {
            id: held.profile,
            username: self.username(held.profile),
            computer: self
                .computers
                .get(&held.computer)
                .map(|one| one.name.clone())
                .unwrap_or_default(),
            own: held.computer == asks,
            set: held.set,
            drawn: false,
        };
        held.into_iter().map(one).collect()
    }
    /// Those of `profiles` that the server drew for another computer than the one that asks.
    fn drawn(&self, profiles: &[i64], asks: Uuid) -> Vec<ChosenElsewhere> {
        let one = |id: &i64| {
            let computer = self.drawn.as_ref()?.get(id).filter(|one| **one != asks)?;
            let name = self.computers.get(computer).map(|one| one.name.clone());
            Some(ChosenElsewhere {
                id: *id,
                username: self.username(*id),
                computer: name.unwrap_or_default(),
                own: false,
                set: None,
                drawn: true,
            })
        };
        profiles.iter().filter_map(one).collect()
    }
    fn of(&self, id: Uuid, plan: &Plan) -> ChosenOfComputer {
        let computer = self.computers.get(&id);
        let turn = self.turn(id, plan);
        ChosenOfComputer {
            set: plan.set,
            computer: id,
            name: computer.map(|one| one.name.clone()).unwrap_or_default(),
            removed: computer.is_none_or(|one| one.removed),
            last_seen: computer.and_then(|one| one.seen).map(time),
            silent: computer.is_none_or(|one| one.quiet(self.at) >= LATE),
            away: self.away(id),
            every: plan.every,
            profiles: plan
                .profiles
                .iter()
                .map(|profile| ChosenProfile {
                    id: *profile,
                    username: self.username(*profile),
                    left: turn.left.contains(profile),
                })
                .collect(),
            due_at: time(plan.due),
            due: !turn.left.is_empty(),
            late: turn.late,
            done_at: plan.done.map(time),
        }
    }
    /// What a run of all profiles leaves to the computers that have them.
    fn for_all(&self) -> ForAll {
        let mut all = ForAll::default();
        if let Some(drawn) = &self.drawn {
            // The sets hold nothing then: the server draws from all profiles.
            all.held.extend(drawn.keys());
            return all;
        }
        let removed = self.removed();
        for (id, plan) in self.plans.all().filter(|(id, _)| !removed.contains(id)) {
            let turn = self.turn(id, plan);
            let late = |id: &&i64| turn.late && turn.left.contains(id);
            all.late.extend(plan.profiles.iter().filter(late));
            all.held.extend(plan.profiles.iter().filter(|id| !late(id)));
            if turn.late {
                all.since = Some(all.since.map_or(plan.due, |since| since.min(plan.due)));
            }
        }
        all
    }
    fn picked(&self, but: Option<Uuid>) -> Vec<ChosenPicked> {
        let others = self.picks.0.iter().filter(|(id, _)| Some(**id) != but);
        let named = others.filter_map(|(id, pick)| {
            let computer = self.computers.get(id).filter(|one| !one.removed)?;
            let names = pick.profiles.iter().filter_map(|id| self.names.get(id));
            Some(ChosenPicked {
                computer: *id,
                name: computer.name.clone(),
                profiles: names.cloned().collect(),
                silent: pick.silent(self.at),
            })
        });
        named.collect()
    }
    fn answer(&self, computer: Option<Uuid>) -> Chosen {
        let (mine, others): (Vec<_>, _) = self
            .plans
            .all()
            .map(|(id, plan)| self.of(id, plan))
            .partition(|one| Some(one.computer) == computer);
        Chosen {
            most: MOST,
            sets: SETS,
            anywhere: true,
            now: time(self.at),
            own: mine.first().cloned(),
            mine,
            others,
            picked: self.picked(computer),
            elsewhere: Vec::new(),
            drawn: self.drawn.is_some(),
        }
    }
}
/// What becomes of the sets of this computer. Gives back how many it was.
pub(crate) async fn leave(
    db: &mut Transaction<'_, Postgres>,
    from: Uuid,
    set: Option<u8>,
    leaves: Leaves,
    by: &str,
) -> Result<usize> {
    if let Leaves::To(to) = leaves {
        let there: bool = sqlx::query_scalar(CONNECTED)
            .bind(to)
            .fetch_one(&mut **db)
            .await
            .map_err(database_error)?;
        if !there {
            return Err(Error::not_found("Client does not exist."));
        }
    }
    let mut now = Now::read(db, &[]).await?;
    let count = now.plans.leave(from, set, leaves)?;
    now.save(db, by).await?;
    if count > 0 {
        tracing::info!(
            event = "sets_left",
            count,
            detail = if leaves == Leaves::End {
                "ended"
            } else {
                "moved"
            },
            stage = "chosen",
            "The sets of a computer went to another one or ended"
        );
    }
    Ok(count)
}
/// Its app begins anew, or never comes back. What was picked there keeps nobody waiting.
pub(crate) async fn forget_picks(db: &mut Transaction<'_, Postgres>, computer: Uuid) -> Result<()> {
    sqlx::query(LOCK)
        .execute(&mut **db)
        .await
        .map_err(database_error)?;
    let mut picks: Picks = read(db, "picks").await?;
    if picks.0.remove(&computer).is_some() {
        save(db, "picks", &picks, "server").await?;
    }
    Ok(())
}
/// How many sets each computer has.
pub(crate) async fn sets(db: &mut PgConnection) -> Result<BTreeMap<Uuid, usize>> {
    let plans: Plans = read(db, "plans").await?;
    let count = |(id, sets): (Uuid, Vec<Plan>)| (id, sets.len());
    Ok(plans.0.into_iter().map(count).collect())
}
/// The profiles that are chosen anywhere, for a run of all.
#[derive(Default)]
pub(crate) struct ForAll {
    /// Their own computers collect from them.
    pub(crate) held: Vec<i64>,
    /// Their turn came long ago and nobody worked on them. Whoever collects from all takes them.
    pub(crate) late: Vec<i64>,
    since: Option<i64>,
}
pub(crate) async fn for_all(db: &mut Transaction<'_, Postgres>) -> Result<ForAll> {
    Ok(Now::read(db, &[]).await?.for_all())
}
pub(super) fn time(seconds: i64) -> Timestamp {
    chrono::DateTime::from_timestamp(seconds, 0)
        .unwrap_or_default()
        .into()
}

#[derive(Clone)]
pub struct ChosenRepository {
    pool: PgPool,
}
impl ChosenRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    async fn begin(&self) -> Result<Transaction<'static, Postgres>> {
        self.pool.begin().await.map_err(database_error)
    }
    /// How many profiles wait for a computer that does not come, and since when. A run of all
    /// that goes on takes them, so nobody has to do anything.
    pub async fn late(&self) -> Result<Option<(u64, Timestamp)>> {
        let mut db = self.begin().await?;
        let all = Now::read(&mut db, &[]).await?.for_all();
        let Some(since) = all.since else {
            return Ok(None);
        };
        let taken: bool = sqlx::query_scalar(TAKEN)
            .fetch_one(&mut *db)
            .await
            .map_err(database_error)?;
        Ok((!taken).then_some((all.late.len() as u64, time(since))))
    }
    /// The server and its archive are there now. While nobody says so, no turn is missed.
    pub async fn there(&self) -> Result<()> {
        let mut db = self.begin().await?;
        sqlx::query(LOCK)
            .execute(&mut *db)
            .await
            .map_err(database_error)?;
        let there: There = read(&mut db, "there").await?;
        let now = there.now(crate::collection::pace::clock(&mut *db).await?);
        save(&mut db, "there", &now, "worker").await?;
        db.commit().await.map_err(database_error)
    }
}

#[async_trait::async_trait]
impl ChosenStore for ChosenRepository {
    async fn chosen(&self, computer: Option<Uuid>) -> Result<Chosen> {
        let mut db = self.begin().await?;
        let now = Now::read(&mut db, &[]).await?;
        // The end of a turn is kept as it was first seen. What is collected later is of the next.
        now.save(&mut db, "server").await?;
        db.commit().await.map_err(database_error)?;
        Ok(now.answer(computer))
    }

    async fn choose(&self, computer: Uuid, change: &ChosenChange) -> Result<Chosen> {
        let mut db = self.begin().await?;
        let mut now = Now::read(&mut db, &change.profiles).await?;
        if !change.profiles.iter().all(|id| now.names.contains_key(id)) {
            return Err(Error::refused(
                Refusal::ProfileUnknown,
                "The library has no such profile.",
            ));
        }
        now.plans.unchanged(computer, change)?;
        let of = change.computer.unwrap_or(computer);
        let all = |plans: &Plans| -> usize {
            let sets = plans.of(of).iter();
            sets.map(|plan| plan.profiles.len()).sum()
        };
        let before = all(&now.plans);
        let held = Others {
            picked: &now.picks,
            removed: &now.removed(),
            now: now.at,
        };
        let elsewhere = now.plans.choose(of, change, &held)?;
        now.settle();
        let by = computer.to_string();
        now.save(&mut db, &by).await?;
        let elsewhere = now.elsewhere(elsewhere, computer);
        if now.plans != now.stored {
            let count = all(&now.plans);
            tracing::info!(
                event = "profiles_chosen",
                count,
                detail = ?(before, change.set, change.every, change.take.len(), elsewhere.len(), of == computer),
                stage = "chosen",
                "A computer collects from other profiles by itself from now on"
            );
        }
        // Its name is not known yet when this is its first choice.
        let answer = Now::read(&mut db, &[]).await?.answer(Some(computer));
        db.commit().await.map_err(database_error)?;
        Ok(Chosen {
            elsewhere,
            ..answer
        })
    }

    async fn passed(&self, computer: Uuid, passed: &ChosenPassed) -> Result<Chosen> {
        let mut db = self.begin().await?;
        let mut now = Now::read(&mut db, &[]).await?;
        let due = passed.due_at.utc().timestamp();
        now.plans.pass(computer, passed.profile, due, now.at);
        now.settle();
        now.save(&mut db, &computer.to_string()).await?;
        db.commit().await.map_err(database_error)?;
        Ok(now.answer(Some(computer)))
    }

    async fn left(&self, computer: Uuid, left: &ChosenLeft) -> Result<Chosen> {
        let mut db = self.begin().await?;
        let now = Now::read(&mut db, &[]).await?;
        let there = now
            .plans
            .of(left.computer)
            .iter()
            .any(|plan| plan.set == left.set);
        if there && !now.away(left.computer) {
            return Err(Error::refused(
                Refusal::ComputerThere,
                "The app of that computer runs. Change its sets there.",
            ));
        }
        let leaves = if left.take {
            Leaves::To(computer)
        } else {
            Leaves::End
        };
        let by = computer.to_string();
        leave(&mut db, left.computer, Some(left.set), leaves, &by).await?;
        let answer = Now::read(&mut db, &[]).await?.answer(Some(computer));
        db.commit().await.map_err(database_error)?;
        Ok(answer)
    }

    async fn picked(&self, computer: Uuid, picked: &ChosenNow) -> Result<Chosen> {
        let mut db = self.begin().await?;
        let mut now = Now::read(&mut db, &picked.profiles).await?;
        let had = now.picks.clone();
        let known = picked.profiles.iter().copied();
        let known: Vec<i64> = known.filter(|id| now.names.contains_key(id)).collect();
        let mut elsewhere = Vec::new();
        if picked.begin {
            let held = Others {
                picked: &now.picks,
                removed: &now.removed(),
                now: now.at,
            };
            let refused = now.plans.refuses(computer, &known, &held);
            elsewhere = now.elsewhere(refused, computer);
            // Told before it begins. What the owner does then all the same wins.
            let told: BTreeSet<i64> = elsewhere.iter().map(|one| one.id).collect();
            let drawn = now.drawn(&known, computer);
            elsewhere.extend(drawn.into_iter().filter(|one| !told.contains(&one.id)));
        }
        if elsewhere.is_empty() {
            now.picks.say(computer, &known, now.at)?;
        }
        if now.picks != had {
            save(&mut db, "picks", &now.picks, &computer.to_string()).await?;
        }
        now.save(&mut db, "server").await?;
        db.commit().await.map_err(database_error)?;
        Ok(Chosen {
            elsewhere,
            ..now.answer(Some(computer))
        })
    }
}
