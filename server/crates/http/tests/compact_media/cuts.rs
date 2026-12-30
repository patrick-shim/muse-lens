//! The server dies between any two steps of a photo: while it looks for the photo, takes its
//! bytes or writes the file. Afterwards the archive and the database agree, and the photo is
//! there once. Every step is cut in turn, with a photo of its own.
use super::{
    arrivals::{Started, begun_again, person},
    support::{Client, Harness, png},
};
use muselens_media::{storage::ARCHIVE_OWNER, worker::ArchiveWorker};
use std::{
    collections::BTreeMap,
    future::{Future, poll_fn},
    path::Path,
    pin::pin,
    task::Poll,
    time::Duration,
};
use uuid::Uuid;

/// Goes on with a piece of work so many times and then drops it as it stands. Whenever the
/// work waits for the database or the disk is one more place to be cut. `None` when it was.
pub async fn cut_after<T>(steps: u32, work: impl Future<Output = T>) -> Option<T> {
    let mut work = pin!(work);
    let mut left = steps;
    poll_fn(|context| match work.as_mut().poll(context) {
        Poll::Ready(done) => Poll::Ready(Some(done)),
        Poll::Pending if left == 0 => Poll::Ready(None),
        Poll::Pending => {
            left -= 1;
            Poll::Pending
        }
    })
    .await
}
/// All files of the archive but its marks, with their SHA-256, by path.
pub fn files(root: &Path, folder: &Path, found: &mut BTreeMap<String, String>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(root, &path, found);
        } else if ![".instagram-archive-id", ARCHIVE_OWNER]
            .iter()
            .any(|mark| path.ends_with(mark))
        {
            let sum =
                muselens_media::base::bytes::hash_bytes(&std::fs::read(&path).unwrap()).unwrap();
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            found.insert(name.into(), sum.sha256);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Look,
    Upload,
    /// The app dies too, and begins again without what it knew.
    UploadAndApp,
    /// And then Instagram sends another file of the photo.
    UploadAndFile,
    Write,
}
/// As a new server process begins, long enough after the old one died.
pub async fn restarted(h: &Harness) -> ArchiveWorker {
    // What the cut server had asked for may still arrive, as a claim with a new lease.
    for _ in 0..200 {
        let busy: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM pg_stat_activity WHERE datname=current_database()
              AND usename=current_user AND pid<>pg_backend_pid() AND state<>'idle')",
        )
        .fetch_one(h.pool())
        .await
        .unwrap();
        if !busy {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    sqlx::query("UPDATE library.processing_tasks SET lease_expires_at=clock_timestamp() WHERE state IN ('processing','publishing')")
        .execute(h.pool())
        .await
        .unwrap();
    let mut worker = h.worker().with_moves(h.archive());
    worker.start().await.expect("the server starts again");
    worker
}
struct Cuts<'a> {
    h: &'a Harness,
    client: &'a Client,
    photos: u32,
}
impl<'a> Cuts<'a> {
    fn new(h: &'a Harness, client: &'a Client) -> Self {
        Self {
            h,
            client,
            photos: 0,
        }
    }
    async fn restarted(&self) -> ArchiveWorker {
        restarted(self.h).await
    }
    async fn started(&mut self) -> (Started, String) {
        self.photos += 1;
        let [_, a, b, c] = self.photos.to_be_bytes();
        let code = format!("CUT{}", self.photos);
        let photo = png([a, b, c, 254]);
        (person(self.h, self.client, &code, &photo).await, code)
    }
    /// One photo whose stage is cut after so many steps. True when the stage was over before.
    async fn cut(&mut self, stage: Stage, steps: u32) -> bool {
        let mut worker = self.restarted().await;
        let (mut slide, code) = self.started().await;
        if stage != Stage::Look {
            self.h.drain(&mut worker).await;
        }
        if stage == Stage::Write {
            assert!(self.h.send(self.client, &slide).await.uploaded);
        }
        let first = slide.payload.clone();
        let keys = [Uuid::new_v4(), Uuid::new_v4()];
        let over = match stage {
            Stage::Upload | Stage::UploadAndApp | Stage::UploadAndFile => {
                cut_after(steps, self.h.send_as(self.client, &slide, keys))
                    .await
                    .is_some()
            }
            Stage::Look | Stage::Write => cut_after(steps, worker.process_one()).await.is_some(),
        };
        drop(worker);
        let mut worker = self.restarted().await;
        self.h.drain(&mut worker).await;
        // The app asks again, as it does whenever the server gave no answer.
        let other = (stage == Stage::UploadAndFile).then(|| {
            let [_, a, b, c] = self.photos.to_be_bytes();
            png([a, b, c, 253])
        });
        if over || ![Stage::UploadAndApp, Stage::UploadAndFile].contains(&stage) {
            self.h.send_again(self.client, &slide, keys).await;
        } else if begun_again(self.h, self.client, &code, &mut slide, other).await {
            self.h.drain(&mut worker).await;
            self.h.send(self.client, &slide).await;
        }
        self.h.end(self.client, &mut worker, &slide).await;
        let copies = self.h.copies(&slide.payload);
        if slide.payload != first {
            // Only the last file that came is stored.
            assert_eq!(self.h.copies(&first), 0, "cut after {steps} steps: {code}");
        }
        assert_eq!(copies, 1, "{stage:?} cut after {steps} steps: {code}");
        over
    }
    /// The computer of the server is gone in the middle of a write, with the photo that it had
    /// taken from the app. A new one goes on with the database and the archive alone.
    async fn lose_computer(&mut self, steps: u32) -> bool {
        let h = self.h;
        let mut worker = self.restarted().await;
        let (slide, code) = self.started().await;
        h.drain(&mut worker).await;
        assert!(h.send(self.client, &slide).await.uploaded);
        h.complete(self.client, &slide.claim).await;
        let over = cut_after(steps, worker.process_one()).await.is_some();
        drop(worker);
        for left in std::fs::read_dir(&h.staging_root).unwrap() {
            let path = left.unwrap().path();
            if path.is_dir() {
                std::fs::remove_dir_all(path).unwrap();
            }
        }
        let mut worker = self.restarted().await;
        for _ in 0..4 {
            h.drain(&mut worker).await;
            h.no_wait().await;
        }
        let (state, saved): (String, bool) = sqlx::query_as(
            "SELECT j.state,p.status='complete' FROM library.jobs j,library.posts p WHERE j.id=$1 AND p.shortcode=$2",
        )
        .bind(Uuid::parse_str(slide.claim["job_id"].as_str().unwrap()).unwrap())
        .bind(&code)
        .fetch_one(&h.pool)
        .await
        .unwrap();
        // Without the photo the collection did not succeed, and the post is still to be collected.
        assert_eq!(
            saved,
            state == "succeeded",
            "lost after {steps} steps: {state}"
        );
        if !saved {
            h.collect(self.client, &mut worker, &code, &slide.payload)
                .await;
        }
        assert_eq!(h.copies(&slide.payload), 1, "lost after {steps} steps");
        over
    }
    /// The archive and the database say the same, in both directions.
    async fn agree(&self) {
        let mut there = BTreeMap::new();
        files(&self.h.archive_root, &self.h.archive_root, &mut there);
        let booked: Vec<(String, String)> = sqlx::query_as(
            "SELECT l.relative_path,p.sha256 FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id WHERE l.state='retained'",
        )
        .fetch_all(self.h.pool())
        .await
        .unwrap();
        assert_eq!(there, booked.into_iter().collect());
        let lost: Vec<String> = sqlx::query_scalar(
            "SELECT o.shortcode FROM library.posts o LEFT JOIN library.post_photos s ON s.post_id=o.id AND s.status='saved' AND s.location_id IS NOT NULL WHERE o.shortcode LIKE 'CUT%' AND s.id IS NULL",
        )
        .fetch_all(self.h.pool())
        .await
        .unwrap();
        assert_eq!(lost, [""; 0]);
        self.h.keeps_its_promises("after a cut").await;
    }
}

/// Cuts this stage after one step, two and so on, until it is over before.
async fn everywhere(stage: Stage) {
    let h = Harness::new().await;
    let client = h.downloader().await;
    let mut cuts = Cuts::new(&h, &client);
    // How often work waits differs a little each time, so one that got through is no end.
    let (mut steps, mut through) = (0, 0);
    while through < 3 {
        through = if cuts.cut(stage, steps).await {
            through + 1
        } else {
            0
        };
        // The bytes take the same way as when only the app dies, so fewer places will do.
        steps += if stage == Stage::UploadAndFile { 3 } else { 1 };
        assert!(steps < 1_000, "{stage:?} never ends");
    }
    println!("{stage:?}: cut within {steps} steps");
    assert!(steps > 10, "{stage:?} was hardly cut");
    cuts.agree().await;
}
// Each test has a database of its own: a server that starts again ends all other work.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn of_the_look() {
    everywhere(Stage::Look).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn of_the_upload() {
    everywhere(Stage::Upload).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn of_the_upload_and_the_app() {
    everywhere(Stage::UploadAndApp).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn of_the_upload_and_the_photo() {
    everywhere(Stage::UploadAndFile).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn of_the_write() {
    everywhere(Stage::Write).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn of_the_computer_for_good() {
    let h = Harness::new().await;
    let client = h.downloader().await;
    let mut cuts = Cuts::new(&h, &client);
    let (mut steps, mut through) = (0, 0);
    while through < 3 {
        through = if cuts.lose_computer(steps).await {
            through + 1
        } else {
            0
        };
        steps += 7;
    }
    println!("computer lost within {steps} steps");
    assert!(steps > 10, "the write was hardly cut");
    cuts.agree().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn of_the_last_name() {
    let h = Harness::new().await;
    let client = h.downloader().await;
    let mut cuts = Cuts::new(&h, &client);
    assert!(cuts.cut(Stage::Write, 10_000).await, "nothing is cut here");
    a_file_is_there_under_both_names(&mut cuts).await;
    cuts.agree().await;
}

/// The power goes after the file got its name and before its temporary name is gone, and
/// another time in the middle of its bytes.
async fn a_file_is_there_under_both_names(cuts: &mut Cuts<'_>) {
    let h = cuts.h;
    let mut worker = cuts.restarted().await;
    let (slide, code) = cuts.started().await;
    h.drain(&mut worker).await;
    assert!(h.send(cuts.client, &slide).await.uploaded);
    let folder = h.archive_root.join(".instagram-tmp");
    let part = |bytes: &[u8]| {
        let path = folder.join(format!("{}.part", Uuid::new_v4()));
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let whole = part(&slide.payload);
    part(&slide.payload[..20]);
    let name = super::arrivals::path(&code);
    std::fs::hard_link(whole, h.file(&name)).unwrap();
    let mut worker = cuts.restarted().await;
    h.end(cuts.client, &mut worker, &slide).await;
    h.holds(&name, &slide.payload);
    // A writer of the last hours may still be at work, so what it left goes later.
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60);
    for left in std::fs::read_dir(&folder).unwrap() {
        let file = std::fs::File::options()
            .write(true)
            .open(left.unwrap().path())
            .unwrap();
        file.set_modified(long_ago).unwrap();
    }
    let mut worker = cuts.restarted().await;
    h.drain(&mut worker).await;
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    h.holds(&name, &slide.payload);
    assert_eq!(h.copies(&slide.payload), 1);
}
