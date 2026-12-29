//! What every chore of the server keeps in the database: its settings, and its runs, which are
//! tasks without a job. The archive worker carries them out, one at a time of each chore.
//!
//! A chore names itself with a [`Named`] and keeps what it finds as JSON in the task, so a new
//! one needs no table. What another version of the server wrote is left alone: neither an
//! unknown mode nor an unknown field stops anything.
use crate::{
    base::{
        audit::{AuditEvent, record},
        maintenance::standstill,
    },
    database_error,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    archive::chores::{Ended, Rhythm},
    base::limits::CHECK_LEASE,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgExecutor, PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

/// Everything that has to be done by turns: asking, planning and beginning a run.
const LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended('muselens.'||$1,0))";
const SETTING: &str =
    "SELECT document FROM library.settings WHERE category=$1 AND name=$2 AND active";
const SET: &str = "INSERT INTO library.settings(category,name,revision_no,schema_version,document,created_by,created_at,activated_at,activated_by,active)
 VALUES($1,$2,1,1,$3,$4,clock_timestamp(),clock_timestamp(),$4,true)
 ON CONFLICT(category,name,revision_no) DO UPDATE SET document=EXCLUDED.document,activated_at=EXCLUDED.activated_at,activated_by=EXCLUDED.activated_by";
const RUNS: &str = "SELECT id,state,details->>'kind' AS mode,created_at,finished_at
 FROM library.processing_tasks WHERE kind=$1 AND job_id IS NULL AND details->>'kind'=ANY($2) ORDER BY created_at DESC,id";
/// How often a run begins again after its program stopped in the middle.
const ATTEMPTS: i32 = 5;

/// How a chore is called where it is stored. None of these may change later.
#[derive(Debug)]
pub struct Named {
    /// The `kind` of its tasks.
    pub task: &'static str,
    /// The `category` of its settings, and the beginning of its names in the audit.
    pub settings: &'static str,
    /// The stage of its lines in the log.
    pub stage: &'static str,
    /// The ways in which it runs, those last that let all others go first.
    pub modes: &'static [&'static str],
    /// The one of them that only shows what would happen.
    pub preview: &'static str,
    /// The error of a run whose program stopped again and again.
    pub interrupted: &'static str,
}

/// A run without what it found.
#[derive(Debug, Clone)]
pub struct Brief {
    pub id: Uuid,
    pub state: String,
    pub mode: String,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}
impl Brief {
    pub fn open(&self) -> bool {
        matches!(self.state.as_str(), "waiting" | "processing")
    }
    pub fn done(&self) -> bool {
        self.state == "done"
    }
}
/// What the owner sees of the runs first.
#[derive(Debug, Clone, Copy)]
pub struct Glance<'a> {
    /// The one that goes on, or else the one that comes next.
    pub open: Option<&'a Brief>,
    /// The last one that was no preview, also when it failed.
    pub last: Option<&'a Brief>,
    /// The last preview, when nothing ran after it.
    pub preview: Option<&'a Brief>,
}
/// The times that the owner set for a chore. A later version may know more about them.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Planned<T> {
    pub schedule: T,
    /// Seconds. Nothing is planned for a time before the owner set it.
    since: i64,
}
/// A mode that comes by itself at set times.
#[derive(Debug)]
pub struct Timed {
    pub mode: &'static str,
    pub rhythm: Rhythm,
    /// Runs of these modes do its work as well.
    pub counts: &'static [&'static str],
}
/// The one that ended last. A long run can end after one that was asked for later.
pub fn last(runs: &[Brief], fits: impl Fn(&Brief) -> bool) -> Option<&Brief> {
    let ended = runs.iter().filter(|run| !run.open() && fits(run));
    ended.max_by_key(|run| run.finished_at)
}
/// One run with what it found so far.
#[derive(Debug)]
pub struct Whole<T> {
    pub asked: bool,
    pub began_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub failed: Option<String>,
    pub found: T,
}

/// A run that this program carries out until the lease ends.
#[derive(Clone, Debug)]
pub struct Claim {
    pub id: Uuid,
    pub fence: i64,
    /// The archive of this worker, as the database calls it.
    pub root: String,
    pub mode: String,
    pub began_at: DateTime<Utc>,
}

#[derive(Clone, Debug)]
pub struct Chores {
    pool: PgPool,
    named: &'static Named,
}
impl Chores {
    pub fn new(pool: PgPool, named: &'static Named) -> Self {
        Self { pool, named }
    }
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
    pub fn stage(&self) -> &'static str {
        self.named.stage
    }
    pub async fn stands_still(&self) -> Result<bool> {
        Ok(standstill(&self.pool).await?.is_some())
    }
    /// A transaction in which nobody else asks for a run of this chore, plans or begins one.
    pub async fn turn(&self) -> Result<Transaction<'static, Postgres>> {
        let mut db = self.pool.begin().await.map_err(database_error)?;
        sqlx::query(LOCK)
            .bind(self.named.stage)
            .execute(&mut *db)
            .await
            .map_err(database_error)?;
        Ok(db)
    }

    pub async fn setting<T: DeserializeOwned + Default>(
        &self,
        from: impl PgExecutor<'_>,
        name: &str,
    ) -> Result<T> {
        let document: Option<Value> = sqlx::query_scalar(SETTING)
            .bind(self.named.settings)
            .bind(name)
            .fetch_optional(from)
            .await
            .map_err(database_error)?;
        document.map_or_else(
            || Ok(T::default()),
            |document| {
                serde_json::from_value(document)
                    .map_err(|_| Error::conflict("A stored setting of this work is invalid."))
            },
        )
    }
    pub async fn set(
        &self,
        db: &mut PgConnection,
        name: &str,
        value: &impl Serialize,
        who: &str,
    ) -> Result<()> {
        let document =
            serde_json::to_value(value).map_err(|_| Error::internal("The setting is invalid."))?;
        sqlx::query(SET)
            .bind(self.named.settings)
            .bind(name)
            .bind(document)
            .bind(who)
            .execute(db)
            .await
            .map_err(database_error)?;
        Ok(())
    }
    pub async fn planned<T: DeserializeOwned + Default>(&self) -> Result<Planned<T>> {
        self.setting(&self.pool, "schedule").await
    }
    /// The owner sets the times of this chore. `told`: as the audit and the log have them.
    pub async fn set_times(&self, schedule: &impl Serialize, told: Value, who: &str) -> Result<()> {
        let mut db = self.turn().await?;
        let since = Utc::now().timestamp();
        self.set(&mut db, "schedule", &Planned { schedule, since }, who)
            .await?;
        self.audit(&mut db, who, "schedule", told).await?;
        db.commit().await.map_err(database_error)?;
        tracing::info!(
            event = "chore_schedule",
            stage = self.stage(),
            "The owner set the times of this work"
        );
        Ok(())
    }
    /// Asks for the first of these that is due, unless one like it goes on or waits.
    pub async fn ask_when_due<T>(
        &self,
        planned: &Planned<T>,
        timed: &[Timed],
        now: DateTime<Utc>,
    ) -> Result<()> {
        let since = DateTime::from_timestamp(planned.since, 0).unwrap_or(now);
        let mut db = self.turn().await?;
        let runs = self.runs(&mut *db).await?;
        for Timed {
            mode,
            rhythm,
            counts,
        } in timed
        {
            let mut same = runs
                .iter()
                .filter(|run| counts.contains(&run.mode.as_str()));
            let last = same.clone().next().map(|run| run.created_at);
            if rhythm.is_due(since, last, now) && !same.any(Brief::open) {
                tracing::info!(
                    event = "chore_due",
                    stage = self.stage(),
                    kind = mode,
                    "It is time for this work"
                );
                self.ask(&mut db, mode, None).await?;
                break;
            }
        }
        db.commit().await.map_err(database_error)
    }
    /// The owner asks for a run.
    pub async fn request(&self, mode: &str, who: &str) -> Result<()> {
        let mut db = self.turn().await?;
        self.ask(&mut db, mode, Some(who)).await?;
        self.audit(&mut db, who, "run", json!({"kind":mode}))
            .await?;
        db.commit().await.map_err(database_error)?;
        tracing::info!(
            event = "chore_asked",
            stage = self.stage(),
            kind = mode,
            "The owner asks for this work"
        );
        Ok(())
    }
    pub fn previews(&self, run: &Brief) -> bool {
        run.mode == self.named.preview
    }
    /// `runs`: newest first.
    pub fn glance<'a>(&self, runs: &'a [Brief]) -> Glance<'a> {
        let politest = |run: &&Brief| self.named.modes.last() == Some(&run.mode.as_str());
        let begun = runs.iter().find(|run| run.state == "processing");
        // In the order in which the worker takes them.
        let waits = runs.iter().rev().filter(|run| run.state == "waiting");
        Glance {
            open: begun.or_else(|| waits.min_by_key(politest)),
            last: last(runs, |run| !self.previews(run)),
            preview: last(runs, |_| true).filter(|run| self.previews(run)),
        }
    }
    /// How many of the last runs failed since one was done, and the last of them. A preview says
    /// nothing about the work itself.
    pub fn failing<'a>(&self, runs: &'a [Brief]) -> Option<(u64, &'a Brief)> {
        let works = |run: &&Brief| !run.open() && !self.previews(run);
        let done = last(runs, |run| works(&run) && run.done()).map(|run| run.finished_at);
        let failed = |run: &Brief| works(&run) && done.is_none_or(|done| run.finished_at > done);
        let count = runs.iter().filter(|run| failed(run)).count() as u64;
        last(runs, failed).map(|run| (count, run))
    }
    /// What the owner did, in the transaction that does it.
    pub async fn audit(
        &self,
        db: &mut Transaction<'_, Postgres>,
        who: &str,
        did: &str,
        detail: Value,
    ) -> Result<()> {
        let event = AuditEvent {
            actor_type: "admin",
            actor_id: who,
            action: &format!("{}.{did}", self.named.settings),
            target_type: "archive",
            target_id: None,
            detail,
        };
        record(db, event).await
    }

    /// Newest first.
    pub async fn runs(&self, from: impl PgExecutor<'_>) -> Result<Vec<Brief>> {
        let rows = sqlx::query(RUNS)
            .bind(self.named.task)
            .bind(self.named.modes)
            .fetch_all(from)
            .await
            .map_err(database_error)?;
        let brief = rows.into_iter().map(|row| Brief {
            id: row.get("id"),
            state: row.get("state"),
            mode: row.get("mode"),
            created_at: row.get("created_at"),
            finished_at: row.get("finished_at"),
        });
        Ok(brief.collect())
    }
    /// What another version wrote is no reason to stop.
    pub async fn whole<T: DeserializeOwned + Default>(&self, id: Uuid) -> Result<Whole<T>> {
        let row = sqlx::query(
            "SELECT coalesce(started_at,created_at) AS began_at,finished_at,error_type,result,requested_by IS NOT NULL AS asked
             FROM library.processing_tasks WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .map_err(database_error)?;
        let found = row.get::<Option<Value>, _>("result");
        Ok(Whole {
            asked: row.get("asked"),
            began_at: row.get("began_at"),
            ended_at: row.get("finished_at"),
            failed: row.get("error_type"),
            found: found
                .and_then(|found| serde_json::from_value(found).ok())
                .unwrap_or_default(),
        })
    }

    /// Changes whenever somebody asks for a run.
    pub async fn asked(&self) -> Result<Option<Uuid>> {
        self.setting(&self.pool, "asked").await
    }
    /// Asks for a run, unless one of this mode waits already. `who`: nobody when it is time.
    pub async fn ask(&self, db: &mut PgConnection, mode: &str, who: Option<&str>) -> Result<()> {
        let waits: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM library.processing_tasks WHERE kind=$1 AND job_id IS NULL
              AND state='waiting' AND details->>'kind'=$2)",
        )
        .bind(self.named.task)
        .bind(mode)
        .fetch_one(&mut *db)
        .await
        .map_err(database_error)?;
        if !waits {
            sqlx::query(
                "INSERT INTO library.processing_tasks(kind,state,requested_by,details) VALUES($1,'waiting',$2,$3)",
            )
            .bind(self.named.task)
            .bind(who)
            .bind(json!({"kind":mode}))
            .execute(&mut *db)
            .await
            .map_err(database_error)?;
        }
        // The worker looks at this short note often, and at the tasks only when it changed.
        self.set(db, "asked", &Uuid::new_v4(), who.unwrap_or("schedule"))
            .await?;
        crate::base::bell::ring(db).await
    }
    /// The next run, when no other one of this chore goes on.
    pub async fn claim(&self, worker: Uuid, archive: Uuid) -> Result<Option<Claim>> {
        if self.stands_still().await? {
            return Ok(None);
        }
        let mut db = self.turn().await?;
        sqlx::query(
            "UPDATE library.processing_tasks SET state='failed',error_type=$3,
              error_message='The program stopped again and again during this work.',finished_at=clock_timestamp(),lease_expires_at=NULL
             WHERE kind=$1 AND job_id IS NULL AND state='processing' AND lease_expires_at<clock_timestamp() AND attempt_number>=$2",
        )
        .bind(self.named.task)
        .bind(ATTEMPTS)
        .bind(self.named.interrupted)
        .execute(&mut *db)
        .await
        .map_err(database_error)?;
        let row = sqlx::query(
            "WITH mine AS MATERIALIZED (SELECT id,state,lease_expires_at,details->>'kind' AS mode,created_at FROM library.processing_tasks
              WHERE kind=$4 AND job_id IS NULL AND state IN ('waiting','processing')),
             next AS (SELECT m.id,r.location_key FROM mine m JOIN library.storage_roots r ON r.archive_uuid=$2
              WHERE m.mode=ANY($5) AND NOT EXISTS(SELECT FROM mine WHERE state='processing' AND lease_expires_at>=clock_timestamp())
              ORDER BY m.mode=$5[cardinality($5)],m.created_at,m.id LIMIT 1)
             UPDATE library.processing_tasks t SET state='processing',worker_id=$1,attempt_number=coalesce(attempt_number,0)+1,
              fence_generation=coalesce(fence_generation,0)+1,lease_expires_at=clock_timestamp()+make_interval(secs=>$3),
              last_heartbeat_at=clock_timestamp(),started_at=coalesce(started_at,clock_timestamp())
             FROM next WHERE t.id=next.id RETURNING t.id,t.fence_generation,t.started_at,next.location_key,t.details->>'kind' AS mode",
        )
        .bind(worker)
        .bind(archive)
        .bind(CHECK_LEASE.as_secs_f64())
        .bind(self.named.task)
        .bind(self.named.modes)
        .fetch_optional(&mut *db)
        .await
        .map_err(database_error)?;
        db.commit().await.map_err(database_error)?;
        Ok(row.map(|row| Claim {
            id: row.get("id"),
            fence: row.get("fence_generation"),
            root: row.get("location_key"),
            mode: row.get("mode"),
            began_at: row.get("started_at"),
        }))
    }
    /// False: another program continues this run.
    pub async fn heartbeat(&self, run: &Claim) -> Result<bool> {
        self.write(run, None).await
    }
    /// Where the run stands, for the screen and for the program that takes it up.
    pub async fn progress(&self, run: &Claim, found: &impl Serialize) -> Result<bool> {
        self.write(run, Some(json!(found))).await
    }
    async fn write(&self, run: &Claim, result: Option<Value>) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE library.processing_tasks SET last_heartbeat_at=clock_timestamp(),result=coalesce($5,result),
              lease_expires_at=clock_timestamp()+make_interval(secs=>$4)
             WHERE id=$1 AND kind=$2 AND state='processing' AND fence_generation=$3",
        )
        .bind(run.id)
        .bind(self.named.task)
        .bind(run.fence)
        .bind(CHECK_LEASE.as_secs_f64())
        .bind(result)
        .execute(&self.pool)
        .await
        .map_err(database_error)?;
        Ok(done.rows_affected() == 1)
    }
    /// Another run waits, to which a long one gives way.
    pub async fn is_waited_for(&self, run: &Claim) -> Result<bool> {
        sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM library.processing_tasks WHERE kind=$2 AND job_id IS NULL AND state='waiting'
              AND details->>'kind'=ANY($3) AND id<>$1)",
        )
        .bind(run.id)
        .bind(self.named.task)
        .bind(self.named.modes)
        .fetch_one(&self.pool)
        .await
        .map_err(database_error)
    }
    /// Photos of a collection that are being stored, to which every chore gives way.
    pub async fn is_storing(&self) -> Result<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM library.receipts WHERE state IN ('verifying_existing','publishing'))")
            .fetch_one(&self.pool)
            .await
            .map_err(database_error)
    }
    /// False: another program continues this run, and nothing was written.
    pub async fn finish(
        &self,
        db: &mut PgConnection,
        run: &Claim,
        ended: &Ended<impl Serialize>,
    ) -> Result<bool> {
        let (state, result, error) = match ended {
            Ended::Done(found) => ("done", Some(json!(found)), None),
            Ended::Cut(found) => ("waiting", Some(json!(found)), None),
            Ended::Failed(error) => ("failed", None, Some(error)),
        };
        let done = sqlx::query(
            "UPDATE library.processing_tasks SET state=$4,result=coalesce($5,result),error_type=$6,error_message=$7,
              finished_at=CASE WHEN $4<>'waiting' THEN clock_timestamp() END,lease_expires_at=NULL,
              attempt_number=CASE WHEN $4='waiting' THEN 0 ELSE attempt_number END
             WHERE id=$1 AND kind=$2 AND state='processing' AND fence_generation=$3",
        )
        .bind(run.id)
        .bind(self.named.task)
        .bind(run.fence)
        .bind(state)
        .bind(result)
        .bind(error.map(|error| error.code.as_str()))
        .bind(error.map(|error| error.message.as_str()))
        .execute(db)
        .await
        .map_err(database_error)?;
        Ok(done.rows_affected() == 1)
    }
}
