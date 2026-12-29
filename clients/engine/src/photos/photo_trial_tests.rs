//! A trial against an invented server and an invented detector, `examples/invented_detector.rs`,
//! which answers for each photo what the test wrote down for it.
use super::*;
use crate::test_http::{Peer, Reply};
use std::{
    collections::BTreeMap,
    io::Cursor,
    sync::atomic::{AtomicU32, Ordering},
};
use uuid::Uuid;

/// `cargo test` builds the examples, but not when it is asked for only some of the tests.
fn detector() -> PathBuf {
    let tests = std::env::current_exe().unwrap();
    let program = format!("invented_detector{}", std::env::consts::EXE_SUFFIX);
    let built = tests.ancestors().nth(2).unwrap().join("examples");
    let program = built.join(program);
    assert!(program.exists(), "cargo build --examples comes first");
    program
}

struct Bench {
    dir: tempfile::TempDir,
    photos: BTreeMap<i64, Vec<u8>>,
}
impl Bench {
    /// Photos with the answers of the detector, numbered from 1.
    fn new(answers: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let policy = AnalysisPolicy::create_with_uncertain(PersonFilter {
            uncertain_threshold: Some(OWNER_UNCERTAIN_THRESHOLD),
            ..PersonFilter::default()
        })
        .unwrap();
        let report = json!({
            "metadata":{"width":900,"height":1200,"format":"PNG","mime_type":"image/png","file_suffix":".png"},
            "analysis":{"decision":"human","had_error":false,
                "policy_sha256":policy.policy_sha256,
                "model_manifest_sha256":policy.model_manifest_sha256,
                "analyzer_version":policy.analyzer_version,
                "decision_policy_version":policy.decision_policy_version,
                "runtime_provider":"onnx_cpu","runtime_versions":{},
                "evidence":{"original_sha256":null,"original_byte_size":null,
                    "components":[{"state":"ok","decision":"human","score":null,"error_type":null}]}}
        });
        std::fs::write(dir.path().join("report"), report.to_string()).unwrap();
        let mut photos = BTreeMap::new();
        for (id, answer) in (1..).zip(answers) {
            let mut bytes = Vec::new();
            image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
                900,
                1200,
                image::Rgb([id as u8, 40, 90]),
            ))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
            let sha256 = hash_bytes(&bytes).unwrap().sha256;
            std::fs::write(dir.path().join(sha256), answer).unwrap();
            photos.insert(id, bytes);
        }
        Self { dir, photos }
    }
    fn request(&self) -> Request {
        Request {
            bootstrap: PathBuf::new(),
            count: 500,
            processor: detector(),
            resources: self.dir.path().to_owned(),
            folder: self.dir.path().canonicalize().unwrap().join("pictures"),
        }
    }
    fn starts(&self) -> usize {
        std::fs::read_to_string(self.dir.path().join("starts")).map_or(0, |all| all.lines().count())
    }
    /// A server that has these photos and answers `other` for every other number.
    async fn server(&self, ids: Vec<i64>, other: u16) -> Peer {
        let photos = self.photos.clone();
        Peer::answering(Uuid::new_v4(), move |asked| {
            assert!(asked.authenticated);
            if asked.path == "/api/v1/photos/sample?count=500" {
                return Reply::Json(200, json!({"photos": ids}));
            }
            let id = asked.path.strip_prefix("/api/v1/photos/").unwrap();
            let id: i64 = id.strip_suffix("/file").unwrap().parse().unwrap();
            match photos.get(&id) {
                Some(bytes) => Reply::Photo(hash_bytes(bytes).unwrap().sha256, bytes.clone()),
                None => Reply::Json(other, json!({"code": "photo_changed"})),
            }
        })
        .await
    }
    async fn run(&self, peer: Peer) -> (Vec<Value>, std::result::Result<(), Why>) {
        let mut told = Vec::new();
        let client = Arc::new(peer.client.clone());
        let end = trial(client, &self.request(), &mut |line| told.push(line)).await;
        (told, end)
    }
}

#[tokio::test]
async fn photos_of_the_server_get_their_score_and_a_small_picture() {
    let bench = Bench::new(&["0.8315", "0.0", "0.2905"]);
    let folder = bench.request().folder;
    bootstrap::private_directory(&folder, true).unwrap();
    bootstrap::atomic_private(&folder.join("99.jpg"), b"of an earlier trial", false).unwrap();

    let (told, end) = bench.run(bench.server(vec![3, 1, 7, 2], 404).await).await;
    assert_eq!(end, Ok(()));
    assert_eq!(
        told,
        [
            json!({"type":"found","all":4}),
            json!({"type":"photo","id":3,"score":0.2905,"file":"3.jpg"}),
            json!({"type":"photo","id":1,"score":0.8315,"file":"1.jpg"}),
            json!({"type":"skipped","id":7}),
            json!({"type":"photo","id":2,"score":0.0,"file":"2.jpg"}),
        ]
    );
    // One program for all of them.
    assert_eq!(bench.starts(), 1);
    let picture = image::open(folder.join("1.jpg")).unwrap();
    assert_eq!((picture.width(), picture.height()), (540, 720));
    let mut left: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, ["1.jpg", "2.jpg", "3.jpg", LOCK]);
}

#[tokio::test]
async fn a_photo_without_an_answer_is_left_out_and_a_broken_detector_ends_the_trial() {
    let bench = Bench::new(&["0.5", "no", "gone", "0.6"]);
    let (told, end) = bench.run(bench.server(vec![1, 2, 3, 4], 404).await).await;
    assert_eq!(end, Ok(()));
    let kinds: Vec<_> = told[1..].iter().map(|line| &line["type"]).collect();
    assert_eq!(kinds, ["photo", "skipped", "skipped", "photo"]);
    assert_eq!(bench.starts(), 2);

    let bench = Bench::new(&["no", "gone", "no", "no", "no", "0.9"]);
    let (told, end) = bench.run(bench.server((1..=6).collect(), 404).await).await;
    assert_eq!(end, Err("detector_broken"));
    assert_eq!(told.len(), 5);
}

#[tokio::test]
async fn a_server_that_cannot_answer_ends_the_trial_with_its_reason() {
    let bench = Bench::new(&["0.5"]);
    let (told, end) = bench.run(bench.server(vec![1, 2], 503).await).await;
    assert_eq!(end, Err("storage_away"));
    assert_eq!(told.len(), 2);

    // One photo that the server fails with is left out. When it fails with all, it is the server.
    let (told, end) = bench.run(bench.server(vec![2, 1], 500).await).await;
    assert_eq!((end, told.len()), (Ok(()), 3));
    let (told, end) = bench.run(bench.server((2..=9).collect(), 500).await).await;
    assert_eq!((end, told.len()), (Err("server_away"), 5));

    for (status, why) in [(404, "server_too_old"), (401, "app_refused")] {
        let peer = Peer::start(vec![Reply::Json(status, json!({}))], Uuid::new_v4()).await;
        assert_eq!(bench.run(peer).await, (vec![], Err(why)));
    }
}

#[tokio::test]
async fn a_photo_that_was_changed_on_the_way_is_asked_for_again() {
    let bench = Bench::new(&["0.5"]);
    let photo = bench.photos[&1].clone();
    let sha256 = hash_bytes(&photo).unwrap().sha256;
    let asked = Arc::new(AtomicU32::new(0));
    let times = asked.clone();
    let peer = Peer::answering(Uuid::new_v4(), move |request| {
        if request.path.contains("sample") {
            return Reply::Json(200, json!({"photos": [1]}));
        }
        let mut bytes = photo.clone();
        if times.fetch_add(1, Ordering::SeqCst) == 0 {
            bytes[900] ^= 1;
        }
        Reply::Photo(sha256.clone(), bytes)
    })
    .await;
    let (told, end) = bench.run(peer).await;
    assert_eq!((end, told.len()), (Ok(()), 2));
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn only_one_trial_runs_at_a_time() {
    let bench = Bench::new(&["0.5"]);
    let alone = room(&bench.request().folder).unwrap();
    let (_, end) = bench.run(bench.server(vec![1], 404).await).await;
    assert_eq!(end, Err("failed"));
    drop(alone);
}
