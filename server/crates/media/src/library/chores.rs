//! Carries out a chore of the server, one run at a time, beside the queue of the archive worker.
//! Its errors never stop the worker. Every chore plans, begins, gives way, goes on after a stop
//! and ends in the same way; only what it does to the photos is its own.
use async_trait::async_trait;
use chrono::Utc;
use muselens_core::{Result, archive::chores::Ended, base::limits::CHECK_LEASE};
use muselens_postgres::{
    archive::chores::{Chores, Claim},
    base::bell::Bell,
    database_error,
};
use serde::Serialize;
use std::time::Duration;
use tokio::{sync::watch, time::Instant};
use uuid::Uuid;

/// How often the short note is looked at that says whether somebody asked for a run.
const NOTE_EVERY: Duration = Duration::from_secs(5);
/// How often the schedule is looked at, and runs whose program stopped. It reads all tasks.
const LOOK_EVERY: Duration = Duration::from_secs(120);
/// Each time this passed, a run says where it stands and looks whether something else has to
/// come first.
const TELL_EVERY: Duration = Duration::from_secs(5);
/// How long a run waits for photos that are being stored. Longer means that they are stuck,
/// and nobody waits for the NAS then.
const GIVE_WAY: Duration = Duration::from_secs(30);

/// How a run that takes long tells where it stands and leaves room for what is more urgent.
pub struct Going<'a> {
    tasks: &'a Chores,
    run: &'a Claim,
    told: Instant,
    looked: Option<Instant>,
}
impl<'a> Going<'a> {
    pub fn new(tasks: &'a Chores, run: &'a Claim) -> Self {
        Self {
            tasks,
            run,
            told: Instant::now(),
            looked: None,
        }
    }
    /// What was found so far, for the owner and for the program that takes the run up.
    pub async fn tell(&mut self, found: &impl Serialize) -> Result<()> {
        self.told = Instant::now();
        // Without the lease, the loop beside this one ends the run.
        self.tasks.progress(self.run, found).await.map(drop)
    }
    /// After every portion. It writes only now and then.
    pub async fn tell_at_times(&mut self, found: &impl Serialize) -> Result<()> {
        if self.told.elapsed() >= TELL_EVERY {
            self.tell(found).await?;
        }
        Ok(())
    }
    /// Before every portion. True: the run ends as [`Ended::Cut`] and goes on later.
    pub async fn has_to_stop(&mut self) -> Result<bool> {
        if self.looked.is_some_and(|at| at.elapsed() < TELL_EVERY) {
            return Ok(false);
        }
        self.looked = Some(Instant::now());
        Ok(self.tasks.stands_still().await? || self.tasks.is_waited_for(self.run).await?)
    }
    /// Before every portion that needs the NAS: photos of a collection come first.
    pub async fn let_photos_first(&self) -> Result<()> {
        let until = Instant::now() + GIVE_WAY;
        while self.tasks.is_storing().await? && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Ok(())
    }
}

#[async_trait]
pub trait Chore: Send + Sync {
    /// What a run finds, and what the next one goes on with.
    type Found: Serialize + Send + Sync;
    fn tasks(&self) -> &Chores;
    fn archive(&self) -> Uuid;
    /// Asks for what is due now.
    async fn plan(&self, now: chrono::DateTime<Utc>) -> Result<()>;
    /// It may be stopped at every `await`, when another program has the run.
    async fn carry_out(&self, run: &Claim) -> Ended<Self::Found>;
    /// Tells the log in numbers what a whole run found. No name of a file is in it.
    fn report(&self, run: &Claim, found: &Self::Found);
    /// Writes down how the run ended.
    async fn finish(&self, run: &Claim, ended: &Ended<Self::Found>) -> Result<()> {
        let mut db = self.tasks().pool().begin().await.map_err(database_error)?;
        self.tasks().finish(&mut db, run, ended).await?;
        db.commit().await.map_err(database_error)
    }

    /// True when it worked on a run.
    async fn run(&self, worker: Uuid) -> Result<bool> {
        self.plan(Utc::now()).await?;
        let Some(claim) = self.tasks().claim(worker, self.archive()).await? else {
            return Ok(false);
        };
        tokio::select! {
            ended = self.carry_out(&claim) => {
                let stage = self.tasks().stage();
                match &ended {
                    Ended::Done(found) => self.report(&claim, found),
                    Ended::Cut(_) => {
                        tracing::info!(event="chore_paused",task_id=%claim.id,kind=claim.mode,stage,"This work gives way and goes on later");
                    }
                    Ended::Failed(error) => {
                        tracing::warn!(event="chore_failed",task_id=%claim.id,kind=claim.mode,error_type=%error.code,stage,"This work did not come to its end");
                    }
                }
                self.finish(&claim, &ended).await?;
            }
            () = lost(self.tasks(), &claim) => {
                tracing::warn!(event="lease_lost",task_id=%claim.id,stage=self.tasks().stage(),"Another program continues this work");
            }
        }
        Ok(true)
    }
    async fn serve(&self, worker: Uuid, mut bell: Bell, mut stopped: watch::Receiver<bool>) {
        let stage = self.tasks().stage();
        let (mut note, mut looked) = (None, None::<Instant>);
        while !*stopped.borrow() {
            let due = looked.is_none_or(|at| at.elapsed() >= LOOK_EVERY);
            match self.tasks().asked().await {
                Ok(asked) if due || asked != note => {
                    match self.run(worker).await {
                        Ok(true) => continue,
                        Ok(false) => (),
                        Err(error) => {
                            tracing::warn!(event="chore_later",error_type=%error.code,stage,"The next run is looked for later");
                        }
                    }
                    (note, looked) = (asked, Some(Instant::now()));
                }
                Ok(_) => (),
                Err(error) => {
                    tracing::debug!(event="chore_note_later",error_type=%error.code,stage,"The note is read later");
                }
            }
            tokio::select! {
                () = tokio::time::sleep(NOTE_EVERY) => (),
                () = bell.rung() => (),
                changed = stopped.changed() => if changed.is_err() { return; },
            }
        }
    }
}
/// Any chore, whatever it finds, for the worker that carries out all of them.
#[async_trait]
pub trait AnyChore: Send + Sync {
    async fn beside(&self, worker: Uuid, bell: Bell, stopped: watch::Receiver<bool>);
}
#[async_trait]
impl<T: Chore> AnyChore for T {
    async fn beside(&self, worker: Uuid, bell: Bell, stopped: watch::Receiver<bool>) {
        self.serve(worker, bell, stopped).await;
    }
}
/// Ends when this program does not have the run any more.
async fn lost(tasks: &Chores, claim: &Claim) {
    loop {
        tokio::time::sleep(CHECK_LEASE / 3).await;
        // Without an answer the lease may still be extended the next time.
        if matches!(tasks.heartbeat(claim).await, Ok(false)) {
            return;
        }
    }
}
