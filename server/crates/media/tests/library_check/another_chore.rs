//! Another chore on the same base, without a table or a route of its own, and what a later
//! version of the server may have left behind.
use super::*;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use muselens_core::{Result, archive::chores::Ended};
use muselens_postgres::archive::chores::{Chores, Claim, Named};
use serde::{Deserialize, Serialize};

static NAMED: Named = Named {
    task: "dedupe",
    settings: "fixture_chore",
    stage: "fixture_chore",
    modes: &["preview", "all"],
    preview: "preview",
    interrupted: "fixture_interrupted",
};
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Counted {
    done: u64,
}
/// Counts to three, and gives way after each number.
struct Counting {
    tasks: Chores,
    archive: Uuid,
}
#[async_trait]
impl Chore for Counting {
    type Found = Counted;
    fn tasks(&self) -> &Chores {
        &self.tasks
    }
    fn archive(&self) -> Uuid {
        self.archive
    }
    async fn plan(&self, _: DateTime<Utc>) -> Result<()> {
        Ok(())
    }
    async fn carry_out(&self, run: &Claim) -> Ended<Counted> {
        let mut found: Counted = self.tasks.whole(run.id).await.unwrap().found;
        found.done += 1;
        assert!(self.tasks.progress(run, &found).await.unwrap());
        if found.done < 3 {
            Ended::Cut(found)
        } else {
            Ended::Done(found)
        }
    }
    fn report(&self, _: &Claim, found: &Counted) {
        assert_eq!(found.done, 3);
    }
}

/// A run in a way that this version does not know.
async fn left_by_a_later_version(pool: &PgPool, task: &str) -> Uuid {
    sqlx::query_scalar("INSERT INTO library.processing_tasks(kind,state,details) VALUES($1,'waiting','{\"kind\":\"later\",\"more\":1}') RETURNING id")
        .bind(task).fetch_one(pool).await.unwrap()
}

pub async fn works_beside_the_check(rig: &Rig) {
    let chore = Counting {
        tasks: Chores::new(rig.pool.clone(), &NAMED),
        archive: rig.files.archive_uuid,
    };
    let ask = async |mode| chore.tasks.request(mode, "owner").await.unwrap();
    let later = [
        left_by_a_later_version(&rig.pool, "dedupe").await,
        left_by_a_later_version(&rig.pool, "archive_scan").await,
    ];
    assert!(!chore.run(rig.worker).await.unwrap());
    assert!(!rig.runs.run(rig.worker).await.unwrap());
    assert_eq!(rig.status().await.running, None);

    // Asked for twice it runs once, and neither sees the runs of the other.
    ask("all").await;
    ask("all").await;
    ask("preview").await;
    assert_eq!(chore.tasks.runs(&rig.pool).await.unwrap().len(), 2);
    let runs = chore.tasks.runs(&rig.pool).await.unwrap();
    let glance = chore.tasks.glance(&runs);
    // The preview was asked for later and comes first.
    assert_eq!(glance.open.unwrap().mode, "preview");
    assert!(glance.last.is_none() && glance.preview.is_none());
    assert_eq!(rig.status().await.running, None);
    rig.quick().await;
    let mut ran = Vec::new();
    while chore.run(rig.worker).await.unwrap() {
        let runs = chore.tasks.runs(&rig.pool).await.unwrap();
        ran.push(runs.iter().filter(|run| run.done()).count());
    }
    // The short one is done before the one that lets others go first, and each goes on where
    // it stood.
    assert_eq!(ran, [0, 0, 1, 1, 1, 2]);
    for run in chore.tasks.runs(&rig.pool).await.unwrap() {
        let whole = chore.tasks.whole::<Counted>(run.id).await.unwrap();
        assert_eq!((whole.found, whole.asked), (Counted { done: 3 }, true));
    }

    // Nothing begins while all work stands still.
    let desk = MaintenanceRepository::new(rig.pool.clone());
    ask("preview").await;
    desk.stop("owner").await.unwrap();
    assert!(!chore.run(rig.worker).await.unwrap());
    desk.start("owner").await.unwrap();
    desk.over().await.unwrap();
    while chore.run(rig.worker).await.unwrap() {}

    // Settings with more in them than this version knows still count.
    sqlx::query("UPDATE library.settings SET document='{\"schedule\":{\"on\":true,\"every_hours\":6,\"full_at\":30,\"later\":1},\"since\":5,\"later\":{}}'
         WHERE category='archive_check' AND name='schedule'").execute(&rig.pool).await.unwrap();
    let schedule = rig.status().await.schedule;
    assert_eq!((schedule.every_hours, schedule.full_at), (6, 30));
    let state: Vec<String> =
        sqlx::query_scalar("SELECT state FROM library.processing_tasks WHERE id=ANY($1)")
            .bind(&later[..])
            .fetch_all(&rig.pool)
            .await
            .unwrap();
    assert_eq!(state, ["waiting", "waiting"]);
}
