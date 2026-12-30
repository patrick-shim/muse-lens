//! The check of the whole archive: its schedule, its runs and the answers of the owner. A run
//! is a task of kind `archive_scan` without a job, and the archive worker carries it out one
//! at a time. The check of one profile is in [`crate::collection::archive_checks`].
use crate::{
    archive::chores::{Brief, Chores, Claim, Named, Timed, Whole, last},
    database_error,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use muselens_core::{
    Result,
    archive::{
        chores::Ended,
        library_check::{ArchiveCheckDesk, Findings, Reread, another_question},
    },
    base::limits::LIBRARY_REREADING,
    base::zone::here,
    contracts::{
        Timestamp,
        archive_check::{
            ArchiveCheck, CheckKind, CheckQuestion, CheckSchedule, CheckStep, EndedCheck,
            FullCheck, RunningCheck,
        },
        web::{Problem, ProblemKind},
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use std::ops::Deref;

/// A full run lets the others go first.
static NAMED: Named = Named {
    task: "archive_scan",
    settings: "archive_check",
    stage: "library_check",
    modes: &["quick", "preview", "full"],
    preview: "preview",
    interrupted: "check_interrupted",
};

/// The times as they are stored. A later version may know more about them.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
struct Times {
    on: bool,
    every_hours: u8,
    full_at: u16,
}
impl Default for Times {
    fn default() -> Self {
        CheckSchedule::default().into()
    }
}
impl From<CheckSchedule> for Times {
    fn from(times: CheckSchedule) -> Self {
        Self {
            on: times.on,
            every_hours: times.every_hours,
            full_at: times.full_at,
        }
    }
}
impl From<Times> for CheckSchedule {
    fn from(times: Times) -> Self {
        Self {
            on: times.on,
            every_hours: times.every_hours,
            full_at: times.full_at,
        }
    }
}
/// Up to which question the owner said Yes and No.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Answers {
    yes: Option<Timestamp>,
    no: Option<Timestamp>,
}

fn text(kind: CheckKind) -> &'static str {
    match kind {
        CheckKind::Quick => "quick",
        CheckKind::Full => "full",
        CheckKind::Preview => "preview",
    }
}
fn kind(text: &str) -> CheckKind {
    match text {
        "full" => CheckKind::Full,
        "preview" => CheckKind::Preview,
        _ => CheckKind::Quick,
    }
}

/// A run that this program carries out until the lease ends.
#[derive(Clone, Debug)]
pub struct LibraryRun {
    pub claim: Claim,
    pub kind: CheckKind,
    /// When a full one stops reading for this time.
    pub until: DateTime<Utc>,
}
impl From<Claim> for LibraryRun {
    fn from(claim: Claim) -> Self {
        Self {
            kind: kind(&claim.mode),
            until: claim.began_at + LIBRARY_REREADING,
            claim,
        }
    }
}
impl Deref for LibraryRun {
    type Target = Claim;
    fn deref(&self) -> &Claim {
        &self.claim
    }
}
/// What earlier runs left.
#[derive(Clone, Debug, Default)]
pub struct Before {
    /// When the last complete listing began.
    pub listed_at: Option<DateTime<Utc>>,
    pub damaged: Vec<String>,
    /// The reading of every file that did not come to its end.
    pub reread: Option<Reread>,
    /// The owner said Yes to everything that was asked about until then.
    pub approved_until: Option<DateTime<Utc>>,
}

#[derive(Clone)]
pub struct LibraryChecks(Chores);
impl Deref for LibraryChecks {
    type Target = Chores;
    fn deref(&self) -> &Chores {
        &self.0
    }
}
impl LibraryChecks {
    pub fn new(pool: PgPool) -> Self {
        Self(Chores::new(pool, &NAMED))
    }
    async fn found(&self, run: &Brief) -> Result<Whole<Findings>> {
        self.whole(run.id).await
    }
    /// Asks for what the schedule wants now. A full run is also a quick one.
    pub async fn plan(&self, now: DateTime<Utc>) -> Result<()> {
        let planned = self.planned::<Times>().await?;
        let schedule = CheckSchedule::from(planned.schedule);
        if !schedule.on {
            return Ok(());
        }
        let timed = |wanted, counts| Timed {
            mode: text(wanted),
            rhythm: schedule.rhythm(wanted),
            counts,
        };
        let timed = [
            timed(CheckKind::Full, &["full"]),
            timed(CheckKind::Quick, &["quick", "full"]),
        ];
        self.ask_when_due(&planned, &timed, now).await
    }
    pub async fn before(&self) -> Result<Before> {
        let answers: Answers = self.setting(self.pool(), "answer").await?;
        let runs = self.runs(self.pool()).await?;
        let mut before = Before {
            approved_until: answers.yes.map(|until| until.utc()),
            ..Before::default()
        };
        if let Some(last) = last(&runs, |run| run.done() && !self.previews(run)) {
            before.damaged = self.found(last).await?.found.damaged;
        }
        before.reread = self.unfinished(&runs).await?;
        before.listed_at = sqlx::query_scalar(
            "SELECT max((result->>'listed_at')::timestamptz) FROM library.processing_tasks
             WHERE kind='archive_scan' AND job_id IS NULL AND state='done' AND details->>'kind'<>'preview'",
        )
        .fetch_one(self.pool())
        .await
        .map_err(database_error)?;
        Ok(before)
    }
    /// Where the reading of every file stopped. A full run that has just begun, or that failed
    /// early, goes on where the one before it did.
    async fn unfinished(&self, runs: &[Brief]) -> Result<Option<Reread>> {
        let full = |run: &&Brief| kind(&run.mode) == CheckKind::Full;
        for run in runs.iter().filter(full).take(5) {
            if let Some(reread) = self.found(run).await?.found.reread {
                return Ok(Some(reread).filter(|reread| !reread.finished));
            }
        }
        Ok(None)
    }
    /// When a run read every file to the end for the last time.
    async fn all_read(&self) -> Result<Option<DateTime<Utc>>> {
        sqlx::query_scalar(
            "SELECT max(finished_at) FROM library.processing_tasks WHERE kind='archive_scan' AND job_id IS NULL
              AND state NOT IN ('waiting','processing') AND result#>>'{reread,finished}'='true'",
        )
        .fetch_one(self.pool())
        .await
        .map_err(database_error)
    }
    pub async fn finish(&self, run: &LibraryRun, ended: &Ended<Findings>) -> Result<bool> {
        let mut db = self.pool().begin().await.map_err(database_error)?;
        let mine = self.0.finish(&mut db, run, ended).await?;
        if matches!(ended, Ended::Done(_)) && run.kind != CheckKind::Preview {
            // The lists of the last run say what is true now. Of the others the numbers stay.
            sqlx::query(
                "UPDATE library.processing_tasks SET result=(result-'damaged'-'asked')||jsonb_build_object('short',true,
                  'report',(result->'report')||'{\"changes\":[],\"problems\":[],\"renamed_folders\":[]}')
                 WHERE kind='archive_scan' AND job_id IS NULL AND state='done' AND id<>$1 AND NOT result ? 'short'",
            )
            .bind(run.id)
            .execute(&mut *db)
            .await
            .map_err(database_error)?;
        }
        db.commit().await.map_err(database_error)?;
        Ok(mine)
    }
    /// What the owner should look at, for the screen of the progress.
    pub async fn problems(&self) -> Result<Vec<Problem>> {
        let mut problems = Vec::new();
        let mut add = |kind, count, at| {
            problems.push(Problem {
                kind,
                username: None,
                count,
                at: Some(at),
                files: Vec::new(),
                said: None,
            });
        };
        let status = self.status().await?;
        if let Some(asked) = status.question.filter(|asked| !asked.declined) {
            add(ProblemKind::MissingFiles, asked.files, asked.until);
        }
        let runs = self.runs(self.pool()).await?;
        if let Some(run) = last(&runs, |run| run.done() && !self.previews(run)) {
            let last = self.found(run).await?;
            let count = last.found.damaged.len() as u64;
            if count > 0 {
                let at = last.ended_at.unwrap_or(last.began_at);
                add(ProblemKind::DamagedFiles, count, at.into());
            }
        }
        // Once is often a NAS that restarts at that moment.
        if let Some((count, run)) = self.failing(&runs).filter(|(count, _)| *count >= 2) {
            let at = run.finished_at.unwrap_or(run.created_at);
            add(ProblemKind::ArchiveCheckFailed, count, at.into());
        }
        Ok(problems)
    }
}

fn ended(brief: &Brief, run: Whole<Findings>) -> EndedCheck {
    EndedCheck {
        kind: kind(&brief.mode),
        asked: run.asked,
        began_at: run.began_at.into(),
        ended_at: run.ended_at.unwrap_or(run.began_at).into(),
        report: run.failed.is_none().then_some(run.found.report),
        failed: run.failed,
    }
}

#[async_trait]
impl ArchiveCheckDesk for LibraryChecks {
    async fn status(&self) -> Result<ArchiveCheck> {
        let schedule = CheckSchedule::from(self.planned::<Times>().await?.schedule);
        let answers: Answers = self.setting(self.pool(), "answer").await?;
        let runs = self.runs(self.pool()).await?;
        let now = Utc::now();
        let next = |kind| schedule.on.then(|| schedule.next(kind, now).into());
        let mut status = ArchiveCheck {
            zone: here().name().into(),
            schedule,
            next_quick: next(CheckKind::Quick),
            next_full: next(CheckKind::Full),
            running: None,
            last: None,
            preview: None,
            full: FullCheck::default(),
            question: None,
        };
        let glance = self.glance(&runs);
        if let Some(run) = glance.open {
            let facts = self.found(run).await?;
            let waiting = run.state == "waiting";
            let Findings { step, done, of, .. } = facts.found;
            status.running = Some(RunningCheck {
                kind: kind(&run.mode),
                step: if waiting { CheckStep::Waiting } else { step },
                done: if waiting { 0 } else { done },
                of: if waiting { 0 } else { of },
                since: facts.began_at.into(),
            });
        }
        if let Some(run) = glance.last {
            status.last = Some(ended(run, self.found(run).await?));
        }
        if let Some(run) = glance.preview {
            status.preview = Some(ended(run, self.found(run).await?));
        }
        // The answer stays open also when the NAS was away the last time.
        if let Some(run) = last(&runs, |run| run.done() && !self.previews(run)) {
            let asked = self.found(run).await?.found.asked;
            let answered = |answer: &Option<Timestamp>, until: &Timestamp| {
                answer
                    .as_ref()
                    .is_some_and(|answer| answer.utc() >= until.utc())
            };
            status.question = asked
                .filter(|asked| !answered(&answers.yes, &asked.until))
                .map(|asked| CheckQuestion {
                    declined: answered(&answers.no, &asked.until),
                    until: asked.until,
                    files: asked.files,
                    folders: asked.folders,
                    paths: asked.paths,
                });
        }
        status.full.finished_at = self.all_read().await?.map(Into::into);
        if let Some(reread) = self.unfinished(&runs).await? {
            (status.full.done, status.full.of) = (reread.done, reread.of);
        }
        Ok(status)
    }
    async fn run(&self, kind: CheckKind, who: &str) -> Result<()> {
        self.request(text(kind), who).await
    }
    async fn answer(&self, until: &Timestamp, yes: bool, who: &str) -> Result<()> {
        let question = self.status().await?.question;
        if question.is_none_or(|asked| asked.until != *until) {
            return Err(another_question());
        }
        let mut db = self.turn().await?;
        let mut answers: Answers = self.setting(&mut *db, "answer").await?;
        *(if yes {
            &mut answers.yes
        } else {
            &mut answers.no
        }) = Some(until.clone());
        self.set(&mut db, "answer", &answers, who).await?;
        if yes {
            self.ask(&mut db, text(CheckKind::Quick), Some(who)).await?;
        }
        let detail = json!({"until":until,"yes":yes});
        self.audit(&mut db, who, "answer", detail).await?;
        db.commit().await.map_err(database_error)?;
        tracing::info!(
            event = "library_check_answered",
            stage = "library_check",
            yes,
            "The owner answered the question of the check"
        );
        Ok(())
    }
    async fn schedule(&self, schedule: CheckSchedule, who: &str) -> Result<()> {
        let schedule = schedule.checked()?;
        self.set_times(&Times::from(schedule), json!(schedule), who)
            .await
    }
}
