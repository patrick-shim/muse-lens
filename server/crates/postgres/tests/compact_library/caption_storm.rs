//! Several computers write captions at the same time. They die in the middle, answer twice or
//! much too late, and are switched off, while the owner writes, asks, chooses and takes photos
//! away. No photo is left without its caption, none gets one twice, and the owner has the last
//! word.
use super::{COUNTED, fixture_for, photo};
use muselens_core::{
    captions::training::Outcome,
    contracts::captions::{CaptionClaimWish, CaptionEnd},
    services::web_views::CaptionWork,
};
use muselens_postgres::captions::{
    caption_claims::CaptionRepository, owner_captions::OwnerCaptions,
};
use sqlx::PgPool;
use std::{collections::BTreeSet, sync::Arc};
use uuid::Uuid;

const COMPUTERS: usize = 4;
const PHOTOS: i64 = 6;
const STEPS: usize = 60;

struct Random(u64);
impl Random {
    fn new(seed: u64) -> Self {
        Self((seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % limit
    }
    fn pick<T: Clone>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.below(from.len())].clone())
    }
}

/// A caption that no other ticket has.
fn text_of(ticket: Uuid) -> Outcome {
    let number = ticket.as_u128() % 1_000_000_000;
    Outcome::Caption(format!(
        "A woman in a blue coat stands beside a wall with the number {number} and looks at the sea while the sun goes down."
    ))
}

struct World {
    pool: PgPool,
    work: CaptionRepository,
    archive: Uuid,
    computers: Vec<Uuid>,
    photos: Vec<i64>,
    wish: CaptionClaimWish,
}
impl World {
    async fn new(seed: u64) -> Self {
        let pool = fixture_for(8).await;
        let archive = sqlx::query_scalar(
            "SELECT archive_uuid FROM library.storage_roots WHERE location_key='compact_fixture'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let mut computers = Vec::new();
        for _ in 0..COMPUTERS {
            computers.push(
                sqlx::query_scalar(
                    "INSERT INTO library.clients(kind,name,os_name,protocol_version,enabled,created_at)
                     VALUES('desktop','storm '||gen_random_uuid(),'macos',1,true,now()) RETURNING id",
                )
                .fetch_one(&pool)
                .await
                .unwrap(),
            );
        }
        let mut photos = Vec::new();
        for number in 0..PHOTOS {
            let number = 2_000_000 + i64::try_from(seed).unwrap() * 100 + number;
            let (id, place) = photo(&pool, number, &format!("{number}.jpg")).await;
            sqlx::query(
                "UPDATE library.photo_locations SET verified_at='x',observed_byte_size=$2 WHERE id=$1",
            )
            .bind(place)
            .bind(number)
            .execute(&pool)
            .await
            .unwrap();
            photos.push(id);
        }
        Self {
            work: CaptionRepository::new(pool.clone()),
            pool,
            archive,
            computers,
            photos,
            wish: CaptionClaimWish {
                provider: "ollama".into(),
                model: "fixture".into(),
                recipe: "r".into(),
            },
        }
    }
    async fn change(&self, sql: &str, photo: i64) {
        sqlx::query(sql)
            .bind(photo)
            .execute(&self.pool)
            .await
            .unwrap();
    }
    async fn offered(&self, computer: Uuid) -> Vec<i64> {
        let offers = self
            .work
            .waiting(computer, self.archive, i64::MAX, false)
            .await;
        let offers = offers.unwrap().into_iter().map(|offer| offer.photo);
        offers.filter(|id| self.photos.contains(id)).collect()
    }

    /// One computer until its steps are over. What the server said it kept.
    async fn computer(self: Arc<Self>, me: Uuid, mut random: Random) -> Vec<String> {
        let mut kept = Vec::new();
        let mut late = Vec::new();
        for step in 0..STEPS {
            if let Some((photo, ticket, outcome)) = random.pick(&late).filter(|_| step % 5 == 0) {
                self.finish(me, photo, ticket, &outcome, &mut kept).await;
            }
            let Some(photo) = random.pick(&self.offered(me).await) else {
                tokio::task::yield_now().await;
                continue;
            };
            let Some(ticket) = self.work.claim(me, photo, &self.wish).await.unwrap() else {
                continue;
            };
            let outcome = match random.below(6) {
                0 => Outcome::NoPerson {
                    policy_sha256: "a".repeat(64),
                    confidence: Some(0.1),
                },
                1 => Outcome::Refused {
                    reason: "format_long".into(),
                },
                _ => text_of(ticket),
            };
            match random.below(4) {
                // It dies, and says so much later or never.
                0 => late.push((photo, ticket, outcome)),
                times => {
                    // The answer of the server is lost, so it is said again.
                    for _ in 0..times {
                        self.finish(me, photo, ticket, &outcome, &mut kept).await;
                    }
                }
            }
        }
        kept
    }
    async fn finish(
        &self,
        me: Uuid,
        photo: i64,
        ticket: Uuid,
        outcome: &Outcome,
        kept: &mut Vec<String>,
    ) {
        let end = self.work.finish(me, photo, ticket, outcome).await.unwrap();
        if let (CaptionEnd::Saved, Outcome::Caption(text)) = (end, outcome) {
            kept.push(text.clone());
        }
    }

    /// The owner, and the time that passes. Returns the last caption that the owner chose for
    /// each photo.
    async fn owner(self: Arc<Self>, mut random: Random) -> Vec<Option<i64>> {
        let captions = OwnerCaptions::new(self.pool.clone());
        let mut last = vec![None; self.photos.len()];
        for step in 0..STEPS * 2 {
            let at = random.below(self.photos.len());
            let photo = self.photos[at];
            let shown = self.shown(photo).await;
            let chosen = match random.below(9) {
                0 => captions
                    .save(photo, shown, &format!("Mine {step}."))
                    .await
                    .unwrap(),
                1 => {
                    let all = self.captions(photo).await;
                    match random.pick(&all) {
                        Some(wanted) => captions.choose(photo, shown, wanted).await.unwrap(),
                        None => None,
                    }
                }
                2 => {
                    captions.regenerate(photo, "owner").await.unwrap();
                    None
                }
                3 => {
                    let request = captions.regenerate(photo, "owner").await.unwrap();
                    if let Some(request) = request {
                        captions.cancel(photo, request).await.unwrap();
                    }
                    None
                }
                4 => {
                    self.change(GONE, photo).await;
                    None
                }
                5 => {
                    self.change(BACK, photo).await;
                    None
                }
                6 => {
                    let one = random.pick(&self.computers).unwrap();
                    sqlx::query("UPDATE library.clients SET enabled=NOT enabled WHERE id=$1")
                        .bind(one)
                        .execute(&self.pool)
                        .await
                        .unwrap();
                    None
                }
                _ => {
                    self.change(LATER, photo).await;
                    None
                }
            };
            if chosen.is_some() {
                last[at] = chosen;
            }
        }
        last
    }
    async fn shown(&self, photo: i64) -> Option<i64> {
        sqlx::query_scalar("SELECT current_caption_id FROM library.photos WHERE id=$1")
            .bind(photo)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
    async fn captions(&self, photo: i64) -> Vec<i64> {
        sqlx::query_scalar("SELECT id FROM library.captions WHERE file_id=$1 ORDER BY id")
            .bind(photo)
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    /// Everything works again, and one computer does what is left.
    async fn calm(&self) {
        sqlx::query("UPDATE library.clients SET enabled=true WHERE name LIKE 'storm %'")
            .execute(&self.pool)
            .await
            .unwrap();
        for photo in &self.photos {
            self.change(BACK, *photo).await;
            self.change(LATER, *photo).await;
        }
        let me = self.computers[0];
        for photo in self.offered(me).await {
            let ticket = self.work.claim(me, photo, &self.wish).await.unwrap();
            let ticket = ticket.expect("What is offered can be claimed");
            let text = text_of(ticket);
            let end = self.work.finish(me, photo, ticket, &text).await.unwrap();
            assert_eq!(end, CaptionEnd::Saved);
        }
        assert!(self.offered(me).await.is_empty());
    }

    async fn check(&self, seed: u64, kept: &BTreeSet<String>, last: &[Option<i64>]) {
        let texts: Vec<String> = sqlx::query_scalar(
            "SELECT caption FROM library.captions WHERE file_id=ANY($1) AND origin='model'",
        )
        .bind(&self.photos)
        .fetch_all(&self.pool)
        .await
        .unwrap();
        let written: BTreeSet<_> = texts.iter().cloned().collect();
        assert_eq!(written.len(), texts.len(), "seed {seed}: written twice");
        assert!(
            kept.is_subset(&written),
            "seed {seed}: said to be kept, and it is not there"
        );
        for (photo, chosen) in self.photos.iter().zip(last) {
            let (shown, origin, person, unasked, open): (
                Option<i64>,
                Option<String>,
                Option<String>,
                i64,
                i64,
            ) = sqlx::query_as(
                "SELECT p.current_caption_id,c.origin,p.person_result,
                  (SELECT count(*) FROM library.processing_tasks t WHERE t.file_id=p.id AND t.kind='caption'
                    AND t.state='saved' AND t.requested_by IS NULL),
                  (SELECT count(*) FROM library.processing_tasks t WHERE t.file_id=p.id AND t.kind='caption'
                    AND t.state IN ('waiting','leased') AND t.requested_by IS NOT NULL)
                 FROM library.photos p LEFT JOIN library.captions c ON c.id=p.current_caption_id WHERE p.id=$1",
            )
            .bind(photo)
            .fetch_one(&self.pool)
            .await
            .unwrap();
            let told = format!("seed {seed}, photo {photo}: {shown:?} {origin:?} {chosen:?}");
            assert!(
                shown.is_some() || person.as_deref() == Some("no_human"),
                "{told}: no caption"
            );
            assert!(unasked <= 1, "{told}: {unasked} captions nobody asked for");
            assert_eq!(open, 0, "{told}: a request nobody answers");
            // Only the owner puts another one in the place of a text of the owner.
            if origin.as_deref() == Some("human") {
                assert_eq!(shown, *chosen, "{told}");
            } else if let Some(chosen) = chosen {
                let by: String =
                    sqlx::query_scalar("SELECT origin FROM library.captions WHERE id=$1")
                        .bind(chosen)
                        .fetch_one(&self.pool)
                        .await
                        .unwrap();
                assert_eq!(by, "model", "{told}: the text of the owner is replaced");
            }
        }
    }
}
const GONE: &str = "UPDATE library.photo_locations SET state='missing',absent_at=clock_timestamp() WHERE file_id=$1";
const BACK: &str =
    "UPDATE library.photo_locations SET state='retained',absent_at=NULL WHERE file_id=$1";
/// The lease of a computer that is gone ends.
const LATER: &str = "UPDATE library.processing_tasks SET lease_expires_at=clock_timestamp()
 WHERE file_id=$1 AND kind='caption' AND state='leased'";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
async fn no_caption_is_lost_or_written_twice() {
    let _counted = COUNTED.lock().await;
    let seeds = std::env::var("MUSELENS_TEST_SEEDS").map_or(8, |seeds| seeds.parse().unwrap());
    for seed in 0..seeds {
        let world = Arc::new(World::new(seed).await);
        let mut random = Random::new(seed);
        let mut next = || Random::new(u64::try_from(random.below(usize::MAX)).unwrap());
        let owner = tokio::spawn(world.clone().owner(next()));
        let work: Vec<_> = world
            .computers
            .iter()
            .map(|me| tokio::spawn(world.clone().computer(*me, next())))
            .collect();
        let mut kept = BTreeSet::new();
        for computer in work {
            kept.extend(computer.await.unwrap());
        }
        let last = owner.await.unwrap();
        world.calm().await;
        world.check(seed, &kept, &last).await;
        world.pool.close().await;
    }
}
