//! What the gallery refuses, asks the library, and shows.
use super::*;
use muselens_core::{
    archive::gallery::{CaptionOutcome, Gallery, GalleryQuestion, PhotoFile},
    contracts::gallery::{
        CaptionsMissing, GalleryCounts, GalleryFolders, GalleryPage, GalleryPhoto, PhotoDetail,
    },
};
use muselens_media::storage::thumbnails::Thumbnails;

struct Album {
    calls: Mutex<Vec<String>>,
    photo: Mutex<PhotoFile>,
    listed: Mutex<Vec<i64>>,
}
fn detail(id: i64) -> PhotoDetail {
    PhotoDetail {
        id,
        width: None,
        height: None,
        bytes: 5,
        places: Vec::new(),
        in_trash: false,
        posts: Vec::new(),
        caption: None,
        offered: None,
        earlier: Vec::new(),
        request: None,
        unwritten: None,
        edited: Vec::new(),
        added_at: None,
        removed_at: None,
    }
}
impl Album {
    /// Of photo 7 the caption changed elsewhere, and there is no photo 9.
    fn changed(&self, id: i64, call: String) -> Result<Option<CaptionOutcome>> {
        self.calls.lock().unwrap().push(call);
        let photo = Box::new(detail(id));
        Ok(match id {
            9 => None,
            7 => Some(CaptionOutcome::Changed(photo)),
            _ => Some(CaptionOutcome::Done(photo)),
        })
    }
}
#[async_trait]
impl Gallery for Album {
    async fn page(&self, question: &GalleryQuestion) -> Result<GalleryPage> {
        self.calls.lock().unwrap().push(format!(
            "{:?} {:?} {:?} {} {}",
            question.view,
            question.folder,
            question.words,
            question.limit,
            question.cursor.is_some()
        ));
        let photo = |id: &i64| GalleryPhoto {
            id: *id,
            width: None,
            height: None,
            caption: None,
            folder: String::new(),
            username: None,
            posted_on: None,
        };
        Ok(GalleryPage {
            photos: self.listed.lock().unwrap().iter().map(photo).collect(),
            next_cursor: None,
        })
    }
    async fn counts(&self) -> Result<GalleryCounts> {
        Err(Error::unavailable("Fixture."))
    }
    async fn missing(&self) -> Result<CaptionsMissing> {
        Ok(CaptionsMissing {
            photos: 0,
            reasons: Vec::new(),
        })
    }
    async fn folders(&self) -> Result<GalleryFolders> {
        Ok(GalleryFolders {
            folders: Vec::new(),
        })
    }
    async fn photo(&self, id: i64) -> Result<Option<PhotoDetail>> {
        Ok((id != 9).then(|| detail(id)))
    }
    async fn file(&self, id: i64) -> Result<Option<PhotoFile>> {
        Ok((id != 9).then(|| self.photo.lock().unwrap().clone()))
    }
    async fn save_caption(
        &self,
        id: i64,
        shown: Option<i64>,
        text: &str,
    ) -> Result<Option<CaptionOutcome>> {
        self.changed(id, format!("save {id} {shown:?} {text}"))
    }
    async fn choose_caption(
        &self,
        id: i64,
        shown: Option<i64>,
        wanted: i64,
    ) -> Result<Option<CaptionOutcome>> {
        self.changed(id, format!("choose {id} {shown:?} {wanted}"))
    }
    async fn ask_caption(&self, id: i64, actor: &str) -> Result<Option<CaptionOutcome>> {
        self.changed(id, format!("ask {id} {actor}"))
    }
    async fn call_off_caption(&self, id: i64) -> Result<Option<CaptionOutcome>> {
        self.changed(id, format!("call off {id}"))
    }
}

/// A folder that is an archive with this file in it, and the gallery over it.
fn album(bytes: &[u8]) -> (tempfile::TempDir, Arc<Album>, Router) {
    let root = tempfile::tempdir().unwrap();
    let archive = Uuid::new_v4();
    std::fs::write(root.path().join(ARCHIVE_SENTINEL), archive.to_string()).unwrap();
    std::fs::create_dir(root.path().join("데모")).unwrap();
    std::fs::write(root.path().join("데모/사진 1.png"), bytes).unwrap();
    let identity = hash_bytes(bytes).unwrap();
    let album = Arc::new(Album {
        calls: Mutex::default(),
        listed: Mutex::default(),
        photo: Mutex::new(PhotoFile {
            sha256: identity.sha256.clone(),
            identity: Some(identity),
            places: vec![("데모".into(), "사진 1.png".into())],
        }),
    });
    let originals = Originals::new(FilesystemArchive {
        staging_root: root.path().into(),
        archive_root: root.path().into(),
        archive_uuid: archive,
        require_mount: false,
    });
    let router = gallery_routes().with_state(GalleryState {
        page: state(Arc::new(Fake::default()), 1).0,
        library: album.clone(),
        pictures: Some(Pictures::new(
            originals,
            Thumbnails::new(root.path().join("small"), 1 << 20, 0),
        )),
    });
    (root, album, router)
}
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(width, height)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}
async fn seen(router: &Router, path: &str) -> (u16, header::HeaderMap, Vec<u8>) {
    let request = Request::get(path)
        .header(header::COOKIE, cookie_header())
        .body(Body::empty())
        .unwrap();
    let answer = router.clone().oneshot(request).await.unwrap();
    let (parts, body) = answer.into_parts();
    let bytes = to_bytes(body, 1 << 24).await.unwrap().to_vec();
    (parts.status.as_u16(), parts.headers, bytes)
}

#[tokio::test]
async fn a_list_asks_for_what_the_address_says_and_nothing_else_is_an_address() {
    let (_root, album, router) = album(b"x");
    let get = async |path: &str| send(&router, "GET", path, Sent::default(), "").await;
    let list = "/web/v1/photos";
    for query in [
        "",
        "?view=week&limit=200",
        "?folder=%EB%8D%B0%EB%AA%A8&q=red+dress&cursor=7.0.0.",
    ] {
        assert_eq!(get(&format!("{list}{query}")).await.0, 200, "{query}");
    }
    assert_eq!(
        *album.calls.lock().unwrap(),
        [
            "All None [] 60 false",
            "Week None [] 200 false",
            "All Some(\"데모\") [\"red\", \"dress\"] 60 true",
        ]
    );
    for wrong in [
        "?view=other",
        "?limit=0",
        "?limit=201",
        "?cursor=x",
        "?view=all&view=all",
        "?other=1",
        "?folder=%00",
        "?reason=waiting",
        "?view=without_caption&reason=%27",
    ] {
        assert_eq!(get(&format!("{list}{wrong}")).await.0, 422, "{wrong}");
    }
    assert_eq!(get("/web/v1/photos/9").await.0, 404);
    assert_eq!(get("/web/v1/photos/x").await.0, 404);
    let reason = format!("{list}?view=without_caption&reason=format_short");
    assert_eq!(get(&reason).await.0, 200);
    let missing = "/web/v1/captions/missing";
    assert_eq!(get(missing).await.0, 200);
    let stranger = Sent {
        session: false,
        ..Sent::default()
    };
    assert_eq!(send(&router, "GET", missing, stranger, "").await.0, 401);
    let (status, answer) = get("/web/v1/photos/counts").await;
    assert_eq!((status, &answer["retryable"]), (503, &json!(true)));
    let nobody = || Sent {
        session: false,
        ..Sent::default()
    };
    for path in [
        "",
        "/counts",
        "/folders",
        "/8",
        "/8/thumb/400",
        "/8/original",
    ] {
        let path = format!("{list}{path}");
        assert_eq!(
            send(&router, "GET", &path, nobody(), "").await.0,
            401,
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_photo_is_shown_small_and_given_away_as_it_is() {
    let photo = png(1440, 1800);
    let (root, _, router) = album(&photo);
    for (size, height) in [("400", 500), ("1600", 1600)] {
        let path = format!("/web/v1/photos/8/thumb/{size}");
        let (status, headers, bytes) = seen(&router, &path).await;
        assert_eq!(
            (status, &headers["content-type"]),
            (200, &"image/jpeg".parse().unwrap())
        );
        assert_eq!(image::load_from_memory(&bytes).unwrap().height(), height);
    }
    let (status, headers, bytes) = seen(&router, "/web/v1/photos/8/original").await;
    assert_eq!((status, bytes), (200, photo));
    assert_eq!(
        headers["content-disposition"],
        "attachment; filename*=UTF-8''%EC%82%AC%EC%A7%84%201.png"
    );
    // The file is another one now, so it is not given out. The small copy is still there.
    std::fs::write(root.path().join("데모/사진 1.png"), b"other").unwrap();
    let (status, _, _) = seen(&router, "/web/v1/photos/8/thumb/400").await;
    assert_eq!(status, 200);
    let (status, _, bytes) = seen(&router, "/web/v1/photos/8/original").await;
    let answer: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!((status, &answer["code"]), (404, &json!("photo_changed")));
    for path in ["8/thumb/500", "9/thumb/400", "9/original"] {
        assert_eq!(
            seen(&router, &format!("/web/v1/photos/{path}")).await.0,
            404
        );
    }
}

#[tokio::test]
async fn a_photo_that_is_gone_is_shown_as_large_as_its_copy() {
    let (_root, album, router) = album(&png(1440, 1800));
    let small = seen(&router, "/web/v1/photos/8/thumb/400").await;
    album.photo.lock().unwrap().places.clear();
    let large = seen(&router, "/web/v1/photos/8/thumb/1600").await;
    assert_eq!((large.0, large.2), (200, small.2));
    assert_eq!(seen(&router, "/web/v1/photos/8/original").await.0, 404);
}

#[tokio::test]
async fn a_file_that_is_no_picture_says_so() {
    let (_root, _, router) = album(b"\xff\xd8 no picture");
    let (status, _, bytes) = seen(&router, "/web/v1/photos/8/thumb/400").await;
    let answer: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!((status, &answer["code"]), (404, &json!("photo_unreadable")));
}

#[tokio::test]
async fn a_caption_is_changed_with_the_right_to_it_and_what_the_page_showed() {
    let (_root, album, router) = album(b"x");
    let steps = [
        ("PUT", "caption", json!({"shown":3,"text":" red dress "})),
        ("PUT", "caption/current", json!({"shown":3,"caption":2})),
        ("POST", "caption/job", json!({})),
        ("POST", "caption/job/cancel", json!({})),
    ];
    for (method, step, body) in &steps {
        let mut good = body.clone();
        good["request_id"] = json!(REQUEST);
        let path = |id| format!("/web/v1/photos/{id}/{step}");
        let ask = async |id, sent, body: &Value| {
            let (status, answer) = send(&router, method, &path(id), sent, &body.to_string()).await;
            (status, answer["code"].as_str().unwrap_or("").to_owned())
        };
        let without = |change: fn(&mut Sent)| {
            let mut sent = Sent::default();
            change(&mut sent);
            sent
        };
        assert_eq!(ask(8, without(|s| s.session = false), &good).await.0, 401);
        assert_eq!(ask(8, without(|s| s.csrf = None), &good).await.0, 403);
        let elsewhere = without(|s| s.origin = "https://attacker.invalid");
        assert_eq!(ask(8, elsewhere, &good).await.0, 403);
        assert_eq!(ask(8, Sent::default(), body).await.0, 422);
        assert!(album.calls.lock().unwrap().is_empty());
        assert_eq!(ask(8, Sent::default(), &good).await.0, 200);
        assert_eq!(ask(9, Sent::default(), &good).await.0, 404);
        assert_eq!(
            ask(7, Sent::default(), &good).await,
            (409, "caption_changed".to_owned())
        );
        let first = std::mem::take(&mut *album.calls.lock().unwrap()).swap_remove(0);
        assert_eq!(
            first,
            match *step {
                "caption" => "save 8 Some(3) red dress",
                "caption/current" => "choose 8 Some(3) 2",
                "caption/job" => "ask 8 fixture-admin",
                _ => "call off 8",
            }
        );
    }
}

#[tokio::test]
async fn only_the_address_at_home_offers_the_gallery() {
    let f = fixture();
    for (host, open) in [("127.0.0.1:8081", true), ("admin.invalid", false)] {
        let request = Request::get("/web/v1/session")
            .header(header::HOST, host)
            .header(header::COOKIE, cookie_header())
            .body(Body::empty())
            .unwrap();
        let answer = f.router.clone().oneshot(request).await.unwrap();
        let bytes = to_bytes(answer.into_body(), 65536).await.unwrap();
        let session: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(session["gallery"], json!(open));
    }
}

#[tokio::test]
async fn small_pictures_of_new_photos_are_there_before_anybody_looks() {
    let (root, album, router) = album(&png(1440, 1800));
    let pictures = Pictures::new(
        Originals::new(FilesystemArchive {
            staging_root: root.path().into(),
            archive_root: root.path().into(),
            archive_uuid: std::fs::read_to_string(root.path().join(ARCHIVE_SENTINEL))
                .unwrap()
                .parse()
                .unwrap(),
            require_mount: false,
        }),
        Thumbnails::new(root.path().join("small"), 1 << 20, 0),
    );
    // There is no photo 9 any more.
    *album.listed.lock().unwrap() = vec![9, 8];
    let mut ready = Ready::new(album.clone(), pictures);
    let (here, away) = (root.path().join(ARCHIVE_SENTINEL), root.path().join("away"));
    std::fs::rename(&here, &away).unwrap();
    assert_eq!(ready.round().await, 0);
    std::fs::rename(&away, &here).unwrap();
    assert_eq!(ready.round().await, 1);
    assert_eq!(ready.round().await, 0);
    std::fs::remove_file(root.path().join("데모/사진 1.png")).unwrap();
    assert_eq!(seen(&router, "/web/v1/photos/8/thumb/400").await.0, 200);
}

#[tokio::test]
async fn a_text_is_measured_as_training_counts_it() {
    let (_root, _, router) = album(b"x");
    for (text, tokens) in [
        (" A photo of a cat. ", json!(6)),
        ("", json!(0)),
        ("고양이", json!(null)),
    ] {
        let body = json!({"request_id": Uuid::new_v4(), "text": text}).to_string();
        let (status, answer) = send(
            &router,
            "POST",
            "/web/v1/captions/length",
            Sent::default(),
            &body,
        )
        .await;
        assert_eq!(
            (status, &answer["tokens"], &answer["most"]),
            (200, &tokens, &json!(65))
        );
    }
}
