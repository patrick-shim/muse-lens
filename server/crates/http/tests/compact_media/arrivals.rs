//! What happens to a collected photo that is already known: every case with real requests,
//! a real worker, real files and the real database.
#[path = "bell.rs"]
mod bell;
#[path = "outages.rs"]
mod outages;
#[path = "trash.rs"]
mod trash;

use super::support::{Client, Harness, PRIVATE_HOST, lease, png, request};
use axum::{body::Body, http::StatusCode};
use chrono::NaiveDate;
use muselens_core::{
    Error, Result,
    names::photo_names::{numbered, standard_name},
    photos::media::{
        AnalysisDecision::{self, Human, NoHuman},
        ArchiveStorage, ArchiveVerificationRequest, ByteIdentity, PublicationEvidence,
        PublicationRequest, PublishedFile, StagedPayload,
    },
};
use muselens_core::{
    contracts::maintenance::MaintenanceState, services::web_views::MaintenanceDesk,
};
use muselens_media::{base::bytes::hash_bytes, storage::FilesystemArchive, worker::ArchiveWorker};
use muselens_postgres::archive::places::{NewPath, link_edited, presence, record_paths};
use muselens_postgres::base::maintenance::MaintenanceRepository;
use serde_json::{Value, json};
use sqlx::Row;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};
use uuid::Uuid;

const OWNER: &str = "download_fixture";
const FOLDER: &str = "Photos";
const ROOT: &str = "compact_fixture";

/// How the download of a slide ended.
pub struct Ended {
    receipt: Value,
    pub uploaded: bool,
}
/// A slide whose bytes were reported and not yet looked for on the NAS.
pub struct Started {
    pub claim: Value,
    pub receipt: Value,
    pub descriptor: Value,
    pub report: String,
    pub payload: Vec<u8>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Slide {
    photo: Option<i64>,
    place: Option<i64>,
    pub status: String,
}

fn name(account: &str, code: &str) -> String {
    let day = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
    standard_name(day, account, code, 1, ".png").unwrap()
}
/// A photo of a person that was reported and not yet looked for.
pub async fn person(h: &Harness, client: &Client, code: &str, payload: &[u8]) -> Started {
    h.start(client, OWNER, code, payload, Human).await
}
/// The app died with the server and begins again: its run ends, and it goes on with the same
/// job. It downloads the photo again unless the server says that it needs nothing more.
/// Instagram may send another file of it then.
pub async fn begun_again(
    h: &Harness,
    client: &Client,
    code: &str,
    slide: &mut Started,
    other: Option<Vec<u8>>,
) -> bool {
    sqlx::query("UPDATE library.job_runs SET lease_expires_at=clock_timestamp() WHERE state IN ('leased','running')")
        .execute(&h.pool)
        .await
        .unwrap();
    let campaign = slide.claim["campaign_id"].as_str().unwrap();
    let campaign = Uuid::parse_str(campaign).unwrap();
    let (claim, ..) = h.claim_campaign(client, campaign, OWNER).await;
    assert_eq!(claim["job_id"], slide.claim["job_id"]);
    slide.claim = claim;
    h.discover(client, &slide.claim, &[code]).await;
    let resumed = h.resume(client, &slide.claim, code).await;
    if resumed["slides"][0]["state"] != "redeclare" {
        return false;
    }
    h.inspect(client, &slide.claim, code).await;
    if let Some(other) = other {
        slide.payload = other;
        let (receipt, descriptor, report) = h
            .analyze(client, &slide.claim, code, &slide.payload, Human)
            .await;
        slide.receipt = receipt;
        slide.descriptor = descriptor;
        slide.report = report.report_id;
    } else {
        slide.receipt = h.declare(client, &slide.claim, code, &slide.payload).await;
    }
    true
}
/// Where its first photo is kept.
pub fn path(code: &str) -> String {
    at(FOLDER, &name(OWNER, code))
}
/// The same picture in other bytes.
fn again(payload: &[u8]) -> Vec<u8> {
    let picture = image::load_from_memory(payload).unwrap().to_rgba8();
    let mut bytes = std::io::Cursor::new(Vec::new());
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        &mut bytes,
        image::codecs::png::CompressionType::Best,
        image::codecs::png::FilterType::Up,
    );
    picture.write_with_encoder(encoder).unwrap();
    let bytes = bytes.into_inner();
    assert_ne!(bytes, payload);
    bytes
}

type Hook = Box<dyn FnOnce() + Send>;
/// The real archive. Something happens just before the next file is written, or the next
/// file is written and its transaction then fails once.
pub(super) struct Disturbed {
    files: FilesystemArchive,
    before_write: Mutex<Option<Hook>>,
    /// Something happens just before the next photo is looked for or written.
    before_work: Mutex<Option<Hook>>,
    /// Which proof of the next written file fails. 0 for none.
    failing_proof: AtomicU32,
    /// It goes away with the next photo that is looked for or written.
    leaves: AtomicBool,
    away: AtomicBool,
    /// Nothing that is asked of it comes to an end, as on a mount whose NAS restarts.
    silent: AtomicBool,
    /// Somebody waits for an answer while it is silent.
    asked: AtomicBool,
    full: AtomicBool,
    /// It is there, and yet this photo cannot be written.
    pub(super) broken: AtomicBool,
    /// It looks well and lets nobody write, as after a change of the rights on the NAS.
    refuses: AtomicBool,
    /// The database is busy whenever a photo is looked for or written.
    busy: AtomicBool,
}
impl Disturbed {
    pub(super) fn new(files: FilesystemArchive) -> Arc<Self> {
        Arc::new(Self {
            files,
            before_write: Mutex::default(),
            before_work: Mutex::default(),
            failing_proof: AtomicU32::default(),
            leaves: AtomicBool::default(),
            away: AtomicBool::default(),
            silent: AtomicBool::default(),
            asked: AtomicBool::default(),
            full: AtomicBool::default(),
            broken: AtomicBool::default(),
            refuses: AtomicBool::default(),
            busy: AtomicBool::default(),
        })
    }
    fn work(&self) -> Result<()> {
        if let Some(hook) = self.before_work.lock().unwrap().take() {
            hook();
        }
        if self.leaves.swap(false, Ordering::Relaxed) {
            self.away.store(true, Ordering::Relaxed);
        }
        if self.broken.load(Ordering::Relaxed) {
            return Err(Error::unavailable("Synthetic failure"));
        }
        if self.busy.load(Ordering::Relaxed) {
            return Err(Error::database_away());
        }
        self.there()
    }
    fn written(&self) -> Result<()> {
        if self.refuses.load(Ordering::Relaxed) {
            return Err(Error::unavailable("Synthetic refusal"));
        }
        Ok(())
    }
    fn there(&self) -> Result<()> {
        while self.silent.load(Ordering::Relaxed) {
            self.asked.store(true, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(5));
        }
        if self.away.load(Ordering::Relaxed) {
            return Err(Error::unavailable("Synthetic outage"));
        }
        Ok(())
    }
}
struct Unproven {
    file: Box<dyn PublicationEvidence>,
    fails_after: u32,
}
impl PublicationEvidence for Unproven {
    fn published(&self) -> &PublishedFile {
        self.file.published()
    }
    fn verify(&mut self) -> Result<()> {
        self.fails_after -= 1;
        if self.fails_after == 0 {
            return Err(Error::unavailable("Synthetic interruption"));
        }
        self.file.verify()
    }
    fn read_payload(&mut self, maximum_bytes: u64) -> Result<Vec<u8>> {
        self.file.read_payload(maximum_bytes)
    }
    fn evidence(&self, stage: &str) -> Value {
        self.file.evidence(stage)
    }
}
impl ArchiveStorage for Disturbed {
    fn verify_archive(&self, archive_uuid: Uuid) -> Result<()> {
        self.there()?;
        self.files.verify_archive(archive_uuid)
    }
    fn owner(&self) -> Result<Option<Uuid>> {
        self.there()?;
        self.files.owner()
    }
    fn belongs_to(&self, server: Uuid) -> Result<()> {
        self.there()?;
        self.files.belongs_to(server)
    }
    fn prove_writable(&self) -> Result<()> {
        self.there()?;
        self.written()?;
        self.files.prove_writable()
    }
    fn has_room(&self) -> Result<bool> {
        Ok(!self.full.load(Ordering::Relaxed))
    }
    fn read_staged(&self, key: &str, maximum_bytes: u64) -> Result<StagedPayload> {
        self.files.read_staged(key, maximum_bytes)
    }
    fn remove_staged(&self, key: &str) -> Result<()> {
        self.files.remove_staged(key)
    }
    fn publish(&self, request: PublicationRequest<'_>) -> Result<Box<dyn PublicationEvidence>> {
        if let Some(hook) = self.before_write.lock().unwrap().take() {
            hook();
        }
        self.work()?;
        self.written()?;
        let file = self.files.publish(request)?;
        Ok(match self.failing_proof.swap(0, Ordering::Relaxed) {
            0 => file,
            fails_after => Box::new(Unproven { file, fails_after }),
        })
    }
    fn reopen_publication(
        &self,
        archive_uuid: Uuid,
        folder: &str,
        identity: &ByteIdentity,
        expected: &PublishedFile,
    ) -> Result<Box<dyn PublicationEvidence>> {
        self.files
            .reopen_publication(archive_uuid, folder, identity, expected)
    }
    fn verify_existing(
        &self,
        request: ArchiveVerificationRequest<'_>,
    ) -> Result<Option<Box<dyn PublicationEvidence>>> {
        self.work()?;
        self.files.verify_existing(request)
    }
    fn sees(&self, folder: &str, name: &str, byte_size: u64) -> Option<bool> {
        self.files.sees(folder, name, byte_size)
    }
    fn folder_names(&self, folder: &str) -> Result<Vec<String>> {
        self.files.folder_names(folder)
    }
}

impl Harness {
    pub async fn drain(&self, worker: &mut ArchiveWorker) {
        while worker.process_one().await.expect("Worker step") {}
    }
    pub async fn start(
        &self,
        client: &Client,
        account: &str,
        code: &str,
        payload: &[u8],
        decision: AnalysisDecision,
    ) -> Started {
        // A post that ended partly is collected again. A complete one is not.
        sqlx::query("UPDATE library.posts SET status='partial' WHERE shortcode=$1")
            .bind(code)
            .execute(&self.pool)
            .await
            .unwrap();
        let claim = self.claim_profile(client, account).await;
        self.discover(client, &claim, &[code]).await;
        self.inspect(client, &claim, code).await;
        let (receipt, descriptor, report) =
            self.analyze(client, &claim, code, payload, decision).await;
        Started {
            claim,
            receipt,
            descriptor,
            report: report.report_id,
            payload: payload.to_vec(),
        }
    }
    /// As the app 0.00.10 does it: whatever may be uploaded is announced.
    pub async fn send(&self, client: &Client, slide: &Started) -> Ended {
        self.send_as(client, slide, [Uuid::new_v4(), Uuid::new_v4()])
            .await
    }
    /// With the numbers of its two requests. The app keeps them for as long as it asks again.
    pub async fn send_as(&self, client: &Client, slide: &Started, keys: [Uuid; 2]) -> Ended {
        let claim = &slide.claim;
        let receipt = self
            .receipt(client, claim, &slide.receipt["receipt_id"])
            .await;
        if receipt["state"] != "awaiting_upload" {
            return Ended {
                receipt,
                uploaded: false,
            };
        }
        Ended {
            receipt,
            uploaded: self.send_again(client, slide, keys).await,
        }
    }
    pub async fn announce(&self, client: &Client, slide: &Started, key: Uuid) -> Value {
        let claim = &slide.claim;
        let mut declaration = slide.descriptor.clone();
        for (key, value) in lease(claim).as_object().unwrap() {
            declaration[key] = value.clone();
        }
        declaration["receipt_id"] = slide.receipt["receipt_id"].clone();
        declaration["report_id"] = json!(slide.report);
        let job = claim["job_id"].as_str().unwrap();
        let reply = self
            .api(
                "POST",
                &format!("/api/v1/jobs/{job}/uploads/init"),
                Some(&client.token),
                Some(key),
                Some(declaration),
            )
            .await;
        reply.expect(StatusCode::OK);
        reply.json()
    }
    /// The requests alone, as when the app got no answer to one of them.
    pub async fn send_again(&self, client: &Client, slide: &Started, keys: [Uuid; 2]) -> bool {
        let claim = &slide.claim;
        let job = claim["job_id"].as_str().unwrap();
        let upload = self.announce(client, slide, keys[0]).await;
        let uploaded = upload["disposition"] == "upload_required";
        if uploaded {
            let headers = [
                ("authorization", format!("Bearer {}", client.token)),
                ("idempotency-key", keys[1].to_string()),
                ("x-job-id", job.into()),
                ("x-run-id", claim["run_id"].as_str().unwrap().into()),
                (
                    "x-lease-token",
                    claim["lease_token"].as_str().unwrap().into(),
                ),
                ("x-fence-generation", claim["fence_generation"].to_string()),
                ("content-length", slide.payload.len().to_string()),
                ("content-type", "image/png".into()),
                (
                    "x-content-sha256",
                    hash_bytes(&slide.payload).unwrap().sha256,
                ),
            ];
            request(
                &self.api,
                "PUT",
                &format!(
                    "/api/v1/uploads/{}/content",
                    upload["upload_id"].as_str().unwrap()
                ),
                PRIVATE_HOST,
                &headers,
                Body::from(slide.payload.clone()),
            )
            .await
            .expect(StatusCode::OK);
        }
        uploaded
    }
    /// Failed tasks are due at once and not in half a minute.
    pub async fn no_wait(&self) {
        sqlx::query("UPDATE library.processing_tasks SET not_before=clock_timestamp() WHERE state='retry_wait'")
            .execute(&self.pool)
            .await
            .unwrap();
    }
    async fn archive_health(&self) -> String {
        sqlx::query_scalar(
            "SELECT verification_status FROM library.storage_roots WHERE location_key=$1",
        )
        .bind(ROOT)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }
    async fn outage_ends(&self, archive: &Disturbed, worker: &mut ArchiveWorker, kind: &str) {
        let waiting: Vec<(String, i32)> = sqlx::query_as(
            "SELECT state,attempt_number FROM library.processing_tasks WHERE kind=$1 AND state='retry_wait'",
        )
        .bind(kind)
        .fetch_all(&self.pool)
        .await
        .unwrap();
        assert_eq!(waiting, [("retry_wait".into(), 0)]);
        // Nothing is tried until it is back.
        self.no_wait().await;
        assert!(worker.process_one().await.is_err());
        archive.away.store(false, Ordering::Relaxed);
    }
    pub async fn end(&self, client: &Client, worker: &mut ArchiveWorker, slide: &Started) {
        self.complete(client, &slide.claim).await;
        self.drain(worker).await;
        let end = self.terminal(client, &slide.claim).await;
        assert_eq!(
            end["state"],
            "succeeded",
            "{end}\n{}",
            self.unfinished().await
        );
    }
    /// The tasks that keep a job open, for the message of a failure.
    async fn unfinished(&self) -> Value {
        sqlx::query_scalar(
            "SELECT coalesce(jsonb_agg(jsonb_build_object('kind',kind,'state',state,'error',error_type,'lease',lease_expires_at-clock_timestamp())),'[]')
              FROM library.processing_tasks WHERE kind IN ('publish','verify','move') AND state NOT IN ('done','succeeded','stopped')",
        )
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }
    async fn collect_as(
        &self,
        client: &Client,
        worker: &mut ArchiveWorker,
        code: &str,
        payload: &[u8],
        decision: AnalysisDecision,
    ) -> Ended {
        let slide = self.start(client, OWNER, code, payload, decision).await;
        self.drain(worker).await;
        let mut ended = self.send(client, &slide).await;
        self.drain(worker).await;
        self.end(client, worker, &slide).await;
        ended.receipt = self
            .receipt(client, &slide.claim, &slide.receipt["receipt_id"])
            .await;
        ended
    }
    /// True when the photo was uploaded.
    pub async fn collect(
        &self,
        client: &Client,
        worker: &mut ArchiveWorker,
        code: &str,
        payload: &[u8],
    ) -> bool {
        self.collect_as(client, worker, code, payload, Human)
            .await
            .uploaded
    }
    pub async fn slide(&self, code: &str) -> Slide {
        let row = sqlx::query(
            "SELECT s.file_id,s.location_id,s.status FROM library.post_photos s
             JOIN library.posts p ON p.id=s.post_id WHERE p.shortcode=$1",
        )
        .bind(code)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        Slide {
            photo: row.get(0),
            place: row.get(1),
            status: row.get(2),
        }
    }
    pub async fn photo(&self, code: &str) -> i64 {
        self.slide(code).await.photo.expect("Linked photo")
    }
    /// Path and state of every place of a photo, oldest first.
    pub async fn places(&self, photo: i64) -> Vec<(String, String)> {
        sqlx::query_as(
            "SELECT relative_path,state FROM library.photo_locations WHERE file_id=$1 AND state<>'filtered' ORDER BY id",
        )
        .bind(photo)
        .fetch_all(&self.pool)
        .await
        .unwrap()
    }
    pub fn file(&self, path: &str) -> PathBuf {
        self.archive_root.join(path)
    }
    pub fn write(&self, path: &str, payload: &[u8]) {
        let file = self.file(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        assert!(!file.exists());
        std::fs::write(file, payload).unwrap();
    }
    #[track_caller]
    pub fn holds(&self, path: &str, payload: &[u8]) {
        assert_eq!(std::fs::read(self.file(path)).expect(path), payload);
    }
    /// How many files of the whole archive have these bytes.
    pub fn copies(&self, payload: &[u8]) -> usize {
        fn count(folder: &std::path::Path, payload: &[u8]) -> usize {
            std::fs::read_dir(folder)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .map(|path| {
                    if path.is_dir() {
                        count(&path, payload)
                    } else {
                        usize::from(std::fs::read(path).unwrap() == payload)
                    }
                })
                .sum()
        }
        count(&self.archive_root, payload)
    }
    /// A file of the owner that is registered already.
    async fn owned(&self, folder: &str, name: &str, payload: &[u8], complete: bool) -> i64 {
        self.write(&PathBuf::from(folder).join(name).to_string_lossy(), payload);
        let bytes = hash_bytes(payload).unwrap();
        let photo: i64 = sqlx::query_scalar(
            "INSERT INTO library.photos(byte_size,sha256,sha512,blake3,hash_completeness,created_at,first_observed_at,added_at,added_via)
             VALUES($1,$2,$3,$4,$5,'x','x',clock_timestamp(),'owner') RETURNING id",
        )
        .bind(i64::try_from(bytes.byte_size).unwrap())
        .bind(bytes.sha256)
        .bind(complete.then_some(bytes.sha512))
        .bind(bytes.blake3)
        .bind(if complete { "complete_triple_hash" } else { "legacy_dual_hash" })
        .fetch_one(&self.pool)
        .await
        .unwrap();
        self.place(photo, folder, name).await;
        photo
    }
    async fn place(&self, photo: i64, folder: &str, name: &str) {
        sqlx::query(
            "INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,verified_at,last_seen_at)
             VALUES($1,$2,$3,$4,'retained','x','x','x')",
        )
        .bind(photo)
        .bind(ROOT)
        .bind(folder)
        .bind(name)
        .execute(&self.pool)
        .await
        .unwrap();
    }
    /// The owner deleted every file of the photo, and the scanner is certain of it.
    async fn delete(&self, photo: i64) {
        for (path, state) in self.places(photo).await {
            if state == "retained" {
                std::fs::remove_file(self.file(&path)).unwrap();
            }
        }
        sqlx::query(
            "UPDATE library.photo_locations SET state='deleted',deleted_at='x' WHERE file_id=$1 AND state='retained'",
        )
        .bind(photo)
        .execute(&self.pool)
        .await
        .unwrap();
    }
    async fn remove(&self, photo: i64) {
        self.delete(photo).await;
        assert!(self.removed(photo).await);
    }
    async fn removed(&self, photo: i64) -> bool {
        let mut db = self.pool.acquire().await.unwrap();
        presence(&mut db, &[photo]).await.unwrap()[0].removed
    }
    /// What the posts of this photo show.
    async fn shown(&self, photo: i64) -> Option<i64> {
        let mut db = self.pool.acquire().await.unwrap();
        presence(&mut db, &[photo]).await.unwrap()[0].shown_file_id
    }
    /// The owner gave the file another name, and the scanner saw it.
    async fn rename(&self, photo: i64, folder: &str, name: &str) {
        let path = self.places(photo).await[0].0.clone();
        let target = self.file(&format!("{folder}/{name}"));
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::rename(self.file(&path), target).unwrap();
        let place: i64 =
            sqlx::query_scalar("SELECT id FROM library.photo_locations WHERE file_id=$1")
                .bind(photo)
                .fetch_one(&self.pool)
                .await
                .unwrap();
        let mut db = self.pool.acquire().await.unwrap();
        let path = NewPath {
            place,
            folder,
            name,
            conflicting: false,
        };
        record_paths(&mut db, &[path], "scanner").await.unwrap();
    }
}
fn at(folder: &str, name: &str) -> String {
    format!("{folder}/{name}")
}
fn retained(path: String) -> Vec<(String, String)> {
    vec![(path, "retained".into())]
}

async fn known_files_are_linked(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    // In the folder of the profile: renamed there, and the old name stays in the history.
    let photo = png([1, 0, 0, 255]);
    let id = h.owned(FOLDER, "holiday.png", &photo, true).await;
    assert!(!h.collect(client, worker, "OWNFOLDER", &photo).await);
    assert_eq!(h.photo("OWNFOLDER").await, id);
    let path = at(FOLDER, &name(OWNER, "OWNFOLDER"));
    assert_eq!(h.places(id).await, retained(path.clone()));
    h.holds(&path, &photo);
    assert_eq!(h.copies(&photo), 1);
    let before: String = sqlx::query_scalar(
        "SELECT detail->'from'->>'name' FROM library.events WHERE event_type IN ('archive_move','place_moved') AND file_id=$1",
    )
    .bind(id)
    .fetch_one(&h.pool)
    .await
    .unwrap();
    assert_eq!(before, "holiday.png");
    // The first standard name stays.
    assert!(!h.collect(client, worker, "OWNFOLDER2", &photo).await);
    assert_eq!(h.photo("OWNFOLDER2").await, id);
    assert_eq!(h.places(id).await, retained(path));

    // Not registered yet.
    let photo = png([1, 1, 0, 255]);
    h.write(&at(FOLDER, "copied.png"), &photo);
    assert!(!h.collect(client, worker, "UNLISTED", &photo).await);
    let id = h.photo("UNLISTED").await;
    assert_eq!(
        h.places(id).await,
        retained(at(FOLDER, &name(OWNER, "UNLISTED")))
    );
    assert_eq!(h.copies(&photo), 1);

    // In the folder of someone else, below it, in the root, and with an old record. The
    // file keeps its folder and the post gets the photo.
    for (number, folder) in ["Someone", "Someone/2019/가을", ""].into_iter().enumerate() {
        let photo = png([2, number as u8, 0, 255]);
        let code = format!("OTHER{number}");
        let id = h.owned(folder, "a.png", &photo, number != 1).await;
        assert!(!h.collect(client, worker, &code, &photo).await, "{folder}");
        assert_eq!(h.photo(&code).await, id);
        let wanted = name(OWNER, &code);
        let path = if folder.is_empty() {
            wanted
        } else {
            at(folder, &wanted)
        };
        assert_eq!(h.places(id).await, retained(path.clone()));
        h.holds(&path, &photo);
        assert_eq!(h.copies(&photo), 1);
        std::fs::remove_file(h.file(&path)).unwrap();
        h.write(&path, &photo);
    }

    // The name is taken by a file that nobody registered.
    let photo = png([3, 0, 0, 255]);
    let other = png([3, 1, 0, 255]);
    let wanted = name(OWNER, "TAKENLINK");
    h.owned("Someone", "b.png", &photo, true).await;
    h.write(&at("Someone", &wanted), &other);
    assert!(!h.collect(client, worker, "TAKENLINK", &photo).await);
    h.holds(&at("Someone", &wanted), &other);
    h.holds(&at("Someone", &numbered(&wanted, 2)), &photo);
}

/// The owner changed files, and nobody has compared the records with the NAS since.
async fn records_can_be_behind(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    // Only the case of a name changed: the same place.
    let photo = png([20, 0, 0, 255]);
    let id = h.owned(FOLDER, "Case.PNG", &photo, true).await;
    std::fs::rename(h.file("Photos/Case.PNG"), h.file("Photos/case.png")).unwrap();
    assert!(!h.collect(client, worker, "CASE", &photo).await);
    assert_eq!(h.photo("CASE").await, id);
    let path = at(FOLDER, &name(OWNER, "CASE"));
    assert_eq!(h.places(id).await, retained(path.clone()));
    h.holds(&path, &photo);

    // A new file beside another one whose name differs only in case. Linked, not renamed.
    let (old, photo) = (png([20, 1, 0, 255]), png([20, 2, 0, 255]));
    let id = h.owned(FOLDER, "Col.png", &old, true).await;
    h.write("Photos/col.png", &photo);
    assert!(!h.collect(client, worker, "BESIDE", &photo).await);
    let conflicting = |path: &str| vec![(path.to_owned(), "conflicting".to_owned())];
    let new = h.photo("BESIDE").await;
    assert_ne!(new, id);
    assert_eq!(h.places(new).await, conflicting("Photos/col.png"));
    h.holds("Photos/Col.png", &old);
    h.holds("Photos/col.png", &photo);

    // Two names were exchanged.
    let (one, two) = (png([20, 3, 0, 255]), png([20, 4, 0, 255]));
    let first = h.owned(FOLDER, "one.png", &one, true).await;
    let second = h.owned(FOLDER, "two.png", &two, true).await;
    std::fs::write(h.file("Photos/one.png"), &two).unwrap();
    std::fs::write(h.file("Photos/two.png"), &one).unwrap();
    assert!(!h.collect(client, worker, "SWAP1", &one).await);
    assert!(!h.collect(client, worker, "SWAP2", &two).await);
    assert_eq!(h.photo("SWAP1").await, first);
    assert_eq!(h.photo("SWAP2").await, second);
    assert_eq!((h.copies(&one), h.copies(&two)), (1, 1));

    // Other bytes were written over a registered photo.
    let (old, photo) = (png([20, 5, 0, 255]), png([20, 6, 0, 255]));
    let id = h.owned(FOLDER, "over.png", &old, true).await;
    std::fs::write(h.file("Photos/over.png"), &photo).unwrap();
    assert!(!h.collect(client, worker, "OVER", &photo).await);
    let new = h.photo("OVER").await;
    assert_eq!(h.places(new).await, conflicting("Photos/over.png"));
    assert_eq!(h.places(id).await, retained("Photos/over.png".into()));
    h.holds("Photos/over.png", &photo);
    // The old photo is not there any more, whatever its record says.
    assert!(h.collect(client, worker, "OVER2", &old).await);
    assert_eq!(h.photo("OVER2").await, id);
    h.holds(&at(FOLDER, &name(OWNER, "OVER2")), &old);

    // The folder is gone, is a file now, or is a link to its new name.
    for (number, folder) in ["Gone", "File", "Link"].into_iter().enumerate() {
        let photo = png([21, number as u8, 0, 255]);
        let code = format!("FOLDER{number}");
        let id = h.owned(folder, "v.png", &photo, true).await;
        std::fs::rename(h.file(folder), h.file(&format!("{folder}-moved"))).unwrap();
        match folder {
            "File" => std::fs::write(h.file(folder), b"no folder").unwrap(),
            "Link" => std::os::unix::fs::symlink("Link-moved", h.file(folder)).unwrap(),
            _ => (),
        }
        assert!(h.collect(client, worker, &code, &photo).await, "{folder}");
        assert_eq!(h.photo(&code).await, id);
        h.holds(&at(FOLDER, &name(OWNER, &code)), &photo);
        h.holds(&format!("{folder}-moved/v.png"), &photo);
    }

    // Of two places only one is there, and that one gets the name.
    let photo = png([22, 0, 0, 255]);
    let id = h.owned("Vanished", "v.png", &photo, true).await;
    std::fs::remove_dir_all(h.file("Vanished")).unwrap();
    h.write("Real/w.png", &photo);
    h.place(id, "Real", "w.png").await;
    assert!(!h.collect(client, worker, "REAL", &photo).await);
    assert_eq!(h.places(id).await[1].0, at("Real", &name(OWNER, "REAL")));
    h.holds(&at("Real", &name(OWNER, "REAL")), &photo);
}

async fn an_owner_name_stays(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    let photo = png([4, 0, 0, 255]);
    assert!(h.collect(client, worker, "NAMED", &photo).await);
    let id = h.photo("NAMED").await;
    h.rename(id, "Best", "mine.png").await;
    assert!(!h.collect(client, worker, "NAMED2", &photo).await);
    assert_eq!(h.photo("NAMED2").await, id);
    assert_eq!(h.places(id).await, retained("Best/mine.png".into()));
    h.holds("Best/mine.png", &photo);
}

async fn a_lost_file_is_stored(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    // Moved by the owner to where nobody looked yet. The records still have the old path.
    let photo = png([5, 0, 0, 255]);
    assert!(h.collect(client, worker, "MOVED", &photo).await);
    let id = h.photo("MOVED").await;
    let old = at(FOLDER, &name(OWNER, "MOVED"));
    std::fs::create_dir_all(h.file("Hidden")).unwrap();
    std::fs::rename(h.file(&old), h.file("Hidden/x.png")).unwrap();
    assert!(h.collect(client, worker, "MOVED2", &photo).await);
    h.holds("Hidden/x.png", &photo);
    let new = at(FOLDER, &name(OWNER, "MOVED2"));
    h.holds(&new, &photo);
    assert_eq!(h.photo("MOVED2").await, id);
    // The first absence only. The place ends when the scanner is certain.
    let absent: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT relative_path,state,absent_at IS NOT NULL FROM library.photo_locations WHERE file_id=$1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(&h.pool)
    .await
    .unwrap();
    assert_eq!(
        absent,
        [
            (old, "retained".into(), true),
            (new, "retained".into(), false)
        ]
    );
    assert!(!h.removed(id).await);

    // Deleted, and collected again for the same post: its place gets the file back.
    let photo = png([5, 1, 0, 255]);
    assert!(h.collect(client, worker, "BACK", &photo).await);
    let id = h.photo("BACK").await;
    let path = at(FOLDER, &name(OWNER, "BACK"));
    std::fs::remove_file(h.file(&path)).unwrap();
    assert!(h.collect(client, worker, "BACK", &photo).await);
    h.holds(&path, &photo);
    assert_eq!(h.places(id).await, retained(path));
}

async fn names_never_collide(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    let (photo, other) = (png([6, 0, 0, 255]), png([6, 1, 0, 255]));
    let wanted = name(OWNER, "TAKEN");
    // Another case is the same name on the Mac.
    let listed = wanted.replace("TAKEN", "taken");
    h.write(&at(FOLDER, &listed), &other);
    assert!(h.collect(client, worker, "TAKEN", &photo).await);
    h.holds(&at(FOLDER, &listed), &other);
    let second = at(FOLDER, &numbered(&wanted, 2));
    h.holds(&second, &photo);
    assert_eq!(h.places(h.photo("TAKEN").await).await, retained(second));

    // Instagram sends the slide in other bytes. Both files stay, and the post keeps its photo.
    let changed = again(&photo);
    let before = h.slide("TAKEN").await;
    assert!(h.collect(client, worker, "TAKEN", &changed).await);
    assert_eq!(h.slide("TAKEN").await, before);
    h.holds(&at(FOLDER, &numbered(&wanted, 3)), &changed);
    h.holds(&at(FOLDER, &numbered(&wanted, 2)), &photo);
}

/// Why a file is gone does not matter. Without one on the NAS the photo is stored.
async fn a_removed_photo_is_stored_again(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    let photo = png([7, 0, 0, 255]);
    assert!(h.collect(client, worker, "GONE", &photo).await);
    let id = h.photo("GONE").await;
    h.remove(id).await;
    // A new post with these bytes, and one more after it.
    assert!(h.collect(client, worker, "GONE2", &photo).await);
    assert_eq!(h.photo("GONE2").await, id);
    assert_eq!(h.slide("GONE2").await.status, "saved");
    h.holds(&at(FOLDER, &name(OWNER, "GONE2")), &photo);
    assert!(!h.removed(id).await);
    assert!(!h.collect(client, worker, "GONE3", &photo).await);
    assert_eq!(h.photo("GONE3").await, id);
    assert_eq!(h.copies(&photo), 1);

    // The same slide again.
    h.remove(id).await;
    assert!(h.collect(client, worker, "GONE", &photo).await);
    assert_eq!(h.photo("GONE").await, id);
    h.holds(&at(FOLDER, &name(OWNER, "GONE")), &photo);
    // And in other bytes: it has the photo that is there. The other posts keep their link.
    h.remove(id).await;
    let newer = again(&photo);
    h.collect_as(client, worker, "GONE", &newer, NoHuman).await;
    assert_eq!(h.photo("GONE").await, id);
    assert!(h.collect(client, worker, "GONE", &newer).await);
    let new = h.photo("GONE").await;
    assert_ne!(new, id);
    assert_eq!(h.slide("GONE").await.status, "saved");
    assert_eq!(h.photo("GONE2").await, id);
    assert_eq!((h.copies(&photo), h.copies(&newer)), (0, 1));

    // The owner puts the old file back, and the scanner saw it.
    h.write("Back/x.png", &photo);
    h.place(id, "Back", "x.png").await;
    assert!(!h.collect(client, worker, "GONE4", &photo).await);
    assert_eq!(h.photo("GONE4").await, id);
    assert_eq!(h.copies(&photo), 1);

    trash::a_photo_out_of_the_archive_is_the_same_one_when_it_comes_back(h, client).await;
}

async fn an_edited_photo_does_not_replace_its_original(
    h: &Harness,
    client: &Client,
    worker: &mut ArchiveWorker,
) {
    let (photo, edit) = (png([8, 0, 0, 255]), png([8, 1, 0, 255]));
    assert!(h.collect(client, worker, "ORIGINAL", &photo).await);
    let id = h.photo("ORIGINAL").await;
    let copy = h.owned("Edits", "edit.png", &edit, true).await;
    let mut db = h.pool.acquire().await.unwrap();
    assert!(link_edited(&mut db, copy, id).await.unwrap());
    drop(db);
    h.delete(id).await;
    assert_eq!(h.shown(id).await, Some(copy));
    assert!(h.collect(client, worker, "ORIGINAL2", &photo).await);
    assert_eq!(h.photo("ORIGINAL2").await, id);
    assert_eq!(h.shown(id).await, Some(id));
    assert_eq!(h.copies(&photo), 1);
    h.holds("Edits/edit.png", &edit);
}

/// Something goes wrong between the choice of a name and the last commit.
async fn interruptions_lose_nothing(h: &Harness, client: &Client) {
    let archive = Disturbed::new(h.archive());
    let mut worker = h.worker_with(archive.clone()).with_moves(h.archive());
    worker.start().await.unwrap();

    // The file was written and the commit failed. The next attempt finds the file.
    let photo = png([23, 0, 0, 255]);
    assert!(h.collect(client, &mut worker, "CUT", &photo).await);
    let id = h.photo("CUT").await;
    h.remove(id).await;
    let newer = again(&photo);
    let slide = h.start(client, OWNER, "CUT", &newer, Human).await;
    h.drain(&mut worker).await;
    assert!(h.send(client, &slide).await.uploaded);
    archive.failing_proof.store(2, Ordering::Relaxed);
    h.drain(&mut worker).await;
    assert_eq!(h.photo("CUT").await, id);
    assert_eq!(h.copies(&newer), 1);
    for _ in 0..200 {
        if h.photo("CUT").await != id {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        h.drain(&mut worker).await;
    }
    h.end(client, &mut worker, &slide).await;
    let new = h.photo("CUT").await;
    assert_ne!(new, id);
    assert_eq!(h.copies(&newer), 1);

    // The owner takes the chosen name at the last moment. That file stays, and the photo
    // comes with the next run.
    let (photo, other) = (png([23, 1, 0, 255]), png([23, 2, 0, 255]));
    let path = at(FOLDER, &name(OWNER, "RACE"));
    let (file, bytes) = (h.file(&path), other.clone());
    let slide = h.start(client, OWNER, "RACE", &photo, Human).await;
    h.drain(&mut worker).await;
    assert!(h.send(client, &slide).await.uploaded);
    *archive.before_write.lock().unwrap() =
        Some(Box::new(move || std::fs::write(file, bytes).unwrap()));
    h.drain(&mut worker).await;
    h.holds(&path, &other);
    assert_eq!(h.copies(&photo), 0);
    let ended = h.terminal(client, &slide.claim).await;
    assert_eq!(ended["state"], "failed", "{ended}");
    // Its run ended with it: the app hears so, and cannot bring the job back to life.
    h.keeps_its_promises("after a job failed under its computer")
        .await;
    let beat = format!(
        "/api/v1/jobs/{}/heartbeat",
        slide.claim["job_id"].as_str().unwrap()
    );
    let mut alive = lease(&slide.claim);
    alive["progress"] = json!({});
    let beat = h
        .api(
            "POST",
            &beat,
            Some(&client.token),
            Some(Uuid::new_v4()),
            Some(alive),
        )
        .await;
    assert_eq!(beat.json()["code"], "lease_lost", "{}", beat.json());
    let ended = h.terminal(client, &slide.claim).await;
    assert_eq!(ended["state"], "failed", "{ended}");
    assert!(h.collect(client, &mut worker, "RACE", &photo).await);
    h.holds(&path, &other);
    let second = numbered(&name(OWNER, "RACE"), 2);
    h.holds(&at(FOLDER, &second), &photo);
}

/// The app stops, and Instagram sends another file of the same photo to the next run. Until a
/// byte of the first file was sent, the last file that came is the one that is stored.
async fn the_photo_comes_as_another_file(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    let next = async |code: &str, slide: &mut Started, payload: &[u8]| {
        assert!(begun_again(h, client, code, slide, Some(payload.to_vec())).await);
    };
    let ends = async |code: &str, slide: &Started, unused: &[&[u8]], worker: &mut ArchiveWorker| {
        h.drain(worker).await;
        assert!(h.send(client, slide).await.uploaded, "{code}");
        h.drain(worker).await;
        h.end(client, worker, slide).await;
        assert_eq!(h.slide(code).await.status, "saved");
        assert_eq!(h.copies(&slide.payload), 1, "{code}");
        for file in unused {
            assert_eq!(h.copies(file), 0, "{code}");
        }
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM library.receipts r JOIN library.post_photos s ON s.id=r.asset_id
             JOIN library.posts p ON p.id=s.post_id WHERE r.kind='asset' AND p.shortcode=$1",
        )
        .bind(code)
        .fetch_one(&h.pool)
        .await
        .unwrap();
        assert_eq!(receipts, 1, "{code}");
    };
    let files = |green: u8| [0, 1, 2].map(|blue| png([24, green, blue, 255]));

    // Only reported, not analyzed.
    let [small, large, _] = files(0);
    let claim = h.claim_profile(client, OWNER).await;
    h.discover(client, &claim, &["LATER1"]).await;
    h.inspect(client, &claim, "LATER1").await;
    let mut slide = Started {
        receipt: h.declare(client, &claim, "LATER1", &small).await,
        claim,
        descriptor: Value::Null,
        report: String::new(),
        payload: small.clone(),
    };
    next("LATER1", &mut slide, &large).await;
    ends("LATER1", &slide, &[&small], worker).await;

    // Analyzed, and not found on the NAS.
    let [small, large, _] = files(1);
    let mut slide = h.start(client, OWNER, "LATER2", &small, Human).await;
    h.drain(worker).await;
    next("LATER2", &mut slide, &large).await;
    ends("LATER2", &slide, &[&small], worker).await;

    // Announced for upload, twice.
    let [small, middle, large] = files(2);
    let mut slide = h.start(client, OWNER, "LATER3", &small, Human).await;
    h.drain(worker).await;
    h.announce(client, &slide, Uuid::new_v4()).await;
    next("LATER3", &mut slide, &middle).await;
    h.drain(worker).await;
    h.announce(client, &slide, Uuid::new_v4()).await;
    next("LATER3", &mut slide, &large).await;
    ends("LATER3", &slide, &[&small, &middle], worker).await;

    // The other file is on the NAS already.
    let [small, large, _] = files(3);
    let mut slide = h.start(client, OWNER, "LATER4", &small, Human).await;
    h.drain(worker).await;
    let path = at(FOLDER, "Owner 24.png");
    h.owned(FOLDER, "Owner 24.png", &large, true).await;
    next("LATER4", &mut slide, &large).await;
    h.drain(worker).await;
    assert!(!h.send(client, &slide).await.uploaded);
    h.end(client, worker, &slide).await;
    assert_eq!(h.copies(&large), 1, "{path}");
    assert_eq!(h.copies(&small), 0);

    // Once it was sent, the first file stays and no other takes its place.
    let [small, large, _] = files(4);
    let slide = h.start(client, OWNER, "LATER5", &small, Human).await;
    h.drain(worker).await;
    assert!(h.send(client, &slide).await.uploaded);
    let reply = h.preflight(client, &slide.claim, "LATER5", &large).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    h.drain(worker).await;
    h.end(client, worker, &slide).await;
    assert_eq!(h.copies(&small), 1);
    assert_eq!(h.copies(&large), 0);
}

async fn a_refused_photo_can_come_later(h: &Harness, client: &Client, worker: &mut ArchiveWorker) {
    let photo = png([10, 0, 0, 255]);
    let ended = h
        .collect_as(client, worker, "NOBODY", &photo, NoHuman)
        .await;
    assert_eq!(ended.receipt["state"], "filtered");
    assert_eq!(h.copies(&photo), 0);
    // A second check of the same slide, and another post with the photo.
    assert!(h.collect(client, worker, "NOBODY", &photo).await);
    assert_eq!(h.slide("NOBODY").await.status, "saved");
    assert!(!h.collect(client, worker, "NOBODY2", &photo).await);
    assert_eq!(h.copies(&photo), 1);
    // A saved photo does not leave its post when a later check refuses it.
    let before = h.slide("NOBODY").await;
    h.collect_as(client, worker, "NOBODY", &photo, NoHuman)
        .await;
    assert_eq!(h.slide("NOBODY").await, before);
}

async fn two_computers_bring_the_same_bytes(
    h: &Harness,
    client: &Client,
    other_client: &Client,
    worker: &mut ArchiveWorker,
) {
    h.profile("second_fixture", "Second").await;
    let photo = png([11, 0, 0, 255]);
    let mut other = h.worker().with_moves(h.archive());
    other.start().await.unwrap();
    let first = h.start(client, OWNER, "BOTH1", &photo, Human).await;
    let second = h
        .start(other_client, "second_fixture", "BOTH2", &photo, Human)
        .await;
    h.drain(worker).await;
    let (one, two) = (
        h.send(client, &first).await,
        h.send(other_client, &second).await,
    );
    // Nobody has the file yet, and only one of them may bring it.
    assert!(one.uploaded != two.uploaded);
    for _ in 0..20 {
        let (one, two) = tokio::join!(worker.process_one(), other.process_one());
        if !one.unwrap() & !two.unwrap() {
            break;
        }
    }
    // The one that waited finds the file now.
    if !(one.uploaded && two.uploaded) {
        h.drain(worker).await;
        h.send(client, &first).await;
        h.send(other_client, &second).await;
        h.drain(worker).await;
    }
    h.end(client, worker, &first).await;
    h.end(other_client, worker, &second).await;
    assert_eq!(h.photo("BOTH1").await, h.photo("BOTH2").await);
    assert_eq!(h.copies(&photo), 1);
    for code in ["BOTH1", "BOTH2"] {
        assert_eq!(h.slide(code).await.status, "saved");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires explicit disconnected compact media fixture socket"]
async fn known_photos_are_never_lost_or_stored_twice() {
    let h = Harness::new().await;
    let client = h.downloader().await;
    let other = h.enroll("Other computer").await;
    let mut worker = h.worker().with_moves(h.archive());
    worker.start().await.unwrap();
    known_files_are_linked(&h, &client, &mut worker).await;
    records_can_be_behind(&h, &client, &mut worker).await;
    an_owner_name_stays(&h, &client, &mut worker).await;
    a_lost_file_is_stored(&h, &client, &mut worker).await;
    names_never_collide(&h, &client, &mut worker).await;
    a_removed_photo_is_stored_again(&h, &client, &mut worker).await;
    an_edited_photo_does_not_replace_its_original(&h, &client, &mut worker).await;
    interruptions_lose_nothing(&h, &client).await;
    the_photo_comes_as_another_file(&h, &client, &mut worker).await;
    super::ended::ended_runs_are_begun_again(&h, &client, &mut worker).await;
    super::ended::a_photo_that_is_looked_for_is_not_passed_over(&h, &client, &mut worker).await;
    super::ended::work_that_was_cut_off_is_free_at_once(&h, &client).await;
    bell::the_worker_hears_of_new_work(&h, &client).await;
    outages::outages_cost_no_tries(&h, &client).await;
    outages::a_silent_archive_is_waited_for(&h, &client).await;
    outages::a_copy_that_stayed_is_cleared(&h).await;
    outages::a_busy_database_costs_no_tries(&h, &client).await;
    outages::a_long_lock_costs_no_tries(&h, &client).await;
    outages::a_clock_set_back_holds_nothing_up(&h, &client).await;
    outages::the_owner_lets_all_work_stand_still(&h, &client).await;
    a_refused_photo_can_come_later(&h, &client, &mut worker).await;
    two_computers_bring_the_same_bytes(&h, &client, &other, &mut worker).await;
    super::computers::a_job_ends_while_it_is_asked_for(&h, &client, &other).await;
    super::computers::another_computer_goes_on(&h, &client, &other, &mut worker).await;
    super::computers::a_post_of_two_profiles(&h, &client, &mut worker).await;
    super::computers::a_run_of_october_goes_on(&h, &client, &mut worker).await;
    h.keeps_its_promises("after all arrivals").await;
    // No change of a name is open. Only the two whose records named each other's file were
    // given up, because the writer read the files first.
    let moves: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT state,error_type,count(*) FROM library.processing_tasks WHERE kind='move' GROUP BY 1,2 ORDER BY 1",
    )
    .fetch_all(&h.pool)
    .await
    .unwrap();
    assert_eq!(moves.len(), 2, "{moves:?}");
    assert_eq!(moves[0].0, "done");
    assert_eq!(
        moves[1],
        ("stopped".into(), Some("other_bytes".into()), 2),
        "{moves:?}"
    );
    outages::a_failing_photo_is_given_up(&h, &client).await;
    h.keeps_its_promises("after a photo was given up").await;
}
