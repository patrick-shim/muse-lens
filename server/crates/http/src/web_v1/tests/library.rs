//! What a connected app asks about the whole library, with its own key.
use super::*;
use muselens_core::{base::hours::Window, contracts::Timestamp};

/// Photo 7 waits, and only one computer may have it.
#[async_trait]
impl CaptionWork for Fake {
    async fn waiting(
        &self,
        computer: Uuid,
        _: Uuid,
        before: i64,
        asked: bool,
    ) -> Result<Vec<CaptionOffer>> {
        assert_eq!(computer, COMPUTER);
        let offer = CaptionOffer {
            photo: 7,
            identity: hash_bytes(PHOTO)?,
            person_checked: true,
            request: None,
            captioned: false,
        };
        Ok(if before > 7 && !asked {
            vec![offer]
        } else {
            Vec::new()
        })
    }
    async fn claim(
        &self,
        computer: Uuid,
        photo: i64,
        writer: &CaptionClaimWish,
    ) -> Result<Option<Uuid>> {
        let call = format!("claim {photo} {} {computer}", writer.model);
        self.calls.lock().unwrap().push(call);
        Ok((!self.stale.load(Ordering::SeqCst)).then_some(COMPUTER))
    }
    async fn finish(
        &self,
        _: Uuid,
        photo: i64,
        ticket: Uuid,
        outcome: &Outcome,
    ) -> Result<CaptionEnd> {
        assert_eq!(ticket, COMPUTER);
        self.calls
            .lock()
            .unwrap()
            .push(format!("finish {photo} {}", outcome.line()));
        Ok(CaptionEnd::Saved)
    }
}

/// What the owner chose for all computers: 10 to 13 and 17 to 22 o'clock.
pub(super) fn split_hours() -> Hours {
    let window = |from: i64, to: i64| Window {
        from: from * 60,
        to: to * 60,
    };
    let windows = vec![window(10, 13), window(17, 22)];
    let hours = Hours {
        windows,
        ..Hours::default()
    };
    hours.by_day()
}
/// Eight o'clock on the first of 1970 there, before any computer begins.
pub(super) const MORNING: i64 = -3_600;
/// The whole day, as the computer that asks begins it.
pub(super) fn hours_of(computer: Option<Uuid>) -> Hours {
    match computer {
        Some(computer) => Hours::default().of(computer),
        None => split_hours(),
    }
}

#[tokio::test]
async fn a_connected_app_reads_captions_and_chooses_photos_with_its_own_key() {
    let fake = Arc::new(Fake::default());
    let router = library_router(AppLibrary {
        agents: fake.clone(),
        library: fake.clone(),
        captions: fake.clone(),
        board: Arc::new(NoBoard),
        health: fake.clone(),
        updates: Updates::default(),
        originals: None,
        faces: FacesDrawn::default(),
    });
    let (captions, choice) = ("/api/v1/captions", "/api/v1/photo-choice");
    let any = r#"{"choice":"any_trace"}"#;
    assert_eq!(from_app(&router, "GET", captions, false, "").await.0, 401);
    assert_eq!(from_app(&router, "GET", choice, false, "").await.0, 401);
    assert_eq!(from_app(&router, "PUT", choice, false, any).await.0, 401);
    assert!(fake.calls.lock().unwrap().is_empty());
    assert_eq!(
        from_app(&router, "GET", captions, true, "").await,
        (200, json!({"waiting":12,"written_today":3}))
    );
    assert_eq!(
        from_app(&router, "GET", choice, true, "").await.1["choice"],
        "person"
    );
    for wrong in [
        "",
        "{}",
        r#"{"choice":"large"}"#,
        r#"{"choice":"person","x":1}"#,
        r#"{"choice":"person","any_trace_from":0.2}"#,
        r#"{"choice":"any_trace","any_trace_from":0.4}"#,
        r#"{"choice":"any_trace","any_trace_from":0.001}"#,
        r#"{"choice":"any_trace","any_trace_from":0.1234}"#,
    ] {
        assert_eq!(
            from_app(&router, "PUT", choice, true, wrong).await.0,
            422,
            "{wrong}"
        );
    }
    fake.calls.lock().unwrap().clear();
    let (status, answer) = from_app(&router, "PUT", choice, true, any).await;
    assert_eq!((status, &answer["choice"]), (200, &json!("any_trace")));
    let made = format!("AnyTrace {COMPUTER}");
    assert_eq!(*fake.calls.lock().unwrap(), ["RecordUse".to_owned(), made]);
    fake.stale.store(true, Ordering::SeqCst);
    assert_eq!(from_app(&router, "PUT", choice, true, any).await.0, 409);
    fake.stale.store(false, Ordering::SeqCst);
    let lower = r#"{"choice":"any_trace","any_trace_from":0.125}"#;
    let (status, answer) = from_app(&router, "PUT", choice, true, lower).await;
    assert_eq!((status, &answer["any_trace_from"]), (200, &json!(0.125)));
}

#[tokio::test]
async fn a_connected_app_sees_what_every_computer_does() {
    let fake = Arc::new(Fake::default());
    let router = library_router(AppLibrary {
        agents: fake.clone(),
        library: fake.clone(),
        captions: fake.clone(),
        board: Arc::new(NoBoard),
        health: fake.clone(),
        updates: Updates::default(),
        originals: None,
        faces: FacesDrawn::default(),
    });
    let path = "/api/v1/computers";
    assert_eq!(from_app(&router, "GET", path, false, "").await.0, 401);
    let (status, answer) = from_app(&router, "GET", path, true, "").await;
    let of = |one: usize| &answer["computers"][one];
    assert_eq!((status, &of(0)["own"]), (200, &json!(true)));
    assert_eq!(of(0).get("work"), None, "it rests");
    assert_eq!(
        (&of(1)["own"], &of(1)["work"]),
        (
            &json!(false),
            &json!({"username":"sample.account","folder":"Sample","post":3,"posts":350})
        )
    );
}

#[tokio::test]
async fn a_connected_app_learns_how_the_server_does_and_that_its_database_is_away() {
    let fake = Arc::new(Fake::default());
    let router = library_router(AppLibrary {
        agents: fake.clone(),
        library: fake.clone(),
        captions: fake.clone(),
        board: Arc::new(NoBoard),
        health: fake.clone(),
        updates: Updates::default(),
        originals: None,
        faces: FacesDrawn::default(),
    });
    let path = "/api/v1/health";
    assert_eq!(from_app(&router, "GET", path, false, "").await.0, 401);
    assert_eq!(
        from_app(&router, "GET", path, true, "").await,
        (
            200,
            json!({"parts":[{"part":"backup","tone":"ok","text":"Fixture."}],"problems":[]})
        )
    );
    fake.stale.store(true, Ordering::SeqCst);
    let (status, answer) = from_app(&router, "GET", path, true, "").await;
    assert_eq!(
        (status, &answer["code"]),
        (503, &json!("database_unavailable"))
    );
}

#[tokio::test]
async fn a_connected_app_reads_and_chooses_the_speed() {
    let fake = Arc::new(Fake::default());
    let router = library_router(AppLibrary {
        agents: fake.clone(),
        library: fake.clone(),
        captions: fake.clone(),
        board: Arc::new(NoBoard),
        health: fake.clone(),
        updates: Updates::default(),
        originals: None,
        faces: FacesDrawn::default(),
    });
    let (path, slow) = ("/api/v1/speed", r#"{"speed":"slow"}"#);
    assert_eq!(from_app(&router, "GET", path, false, "").await.0, 401);
    assert_eq!(from_app(&router, "PUT", path, false, slow).await.0, 401);
    let (status, answer) = from_app(&router, "GET", path, true, "").await;
    assert_eq!((status, &answer["speed"]), (200, &json!("normal")));
    // The app is told when its own computer begins its day.
    let own = hours_of(Some(COMPUTER)).opens(MORNING);
    assert!((MORNING + 1..=3_600).contains(&own));
    let own = Timestamp::from(chrono::DateTime::from_timestamp(own, 0).unwrap());
    assert_eq!(answer["hours"]["opens_at"], json!(own));
    assert_eq!(answer["hours"]["can_begin"], json!(true));
    let offers: Vec<_> = answer["offers"].as_array().unwrap().iter().collect();
    assert_eq!(offers.len(), 3);
    assert_eq!(
        offers[1],
        &json!({"speed":"normal","minutes_for_100_posts":185,"posts_a_day":500})
    );
    // Nothing but the three, so also no way around a wait.
    for wrong in [
        "{}",
        r#"{"speed":"none"}"#,
        r#"{"speed":"fast","factor":1}"#,
        r#"{"speed":0}"#,
        r#"{"hours":{"on":true,"windows":[]}}"#,
        r#"{"hours":{"on":true,"windows":[{"from":600,"to":600}]}}"#,
        r#"{"free":{"until":"1999-01-01T00:00:00Z"}}"#,
        r#"{"free":"always"}"#,
        r#"{"day":"always"}"#,
        r#"{"count":"never"}"#,
        r#"{"day":{"until":"1970-01-02T00:00:01Z"}}"#,
    ] {
        assert_eq!(from_app(&router, "PUT", path, true, wrong).await.0, 422);
    }
    fake.calls.lock().unwrap().clear();
    let (status, answer) = from_app(&router, "PUT", path, true, slow).await;
    assert_eq!((status, &answer["speed"]), (200, &json!("slow")));
    let made = format!("Slow {COMPUTER}");
    assert_eq!(*fake.calls.lock().unwrap(), ["RecordUse".to_owned(), made]);
    // The fixture's clock stands at nine in the morning in Korea.
    let ten = json!("1970-01-01T01:00:00Z");
    assert_eq!(
        answer["hours"],
        json!({"zone":"Asia/Seoul","on":true,"windows":[{"from":600,"to":780},{"from":1020,"to":1320}],"opens_at":ten})
    );
    let (_, answer) = from_app(&router, "PUT", path, true, r#"{"free":"once"}"#).await;
    assert_eq!(answer["hours"]["free_until"], ten);
    assert_eq!(answer["hours"]["opens_at"], Value::Null);
    let day = r#"{"day":{"until":"1970-01-01T04:00:00Z"}}"#;
    let (_, answer) = from_app(&router, "PUT", path, true, day).await;
    assert_eq!(
        answer["hours"]["day_free_until"],
        json!("1970-01-01T04:00:00Z")
    );
    let (_, answer) = from_app(&router, "PUT", path, true, r#"{"day":"end"}"#).await;
    assert_eq!(answer["hours"]["day_free_until"], Value::Null);
    let hours = r#"{"hours":{"on":false,"windows":[{"from":0,"to":1440}]}}"#;
    let (_, answer) = from_app(&router, "PUT", path, true, hours).await;
    assert_eq!(
        answer["hours"],
        json!({"zone":"Asia/Seoul","on":true,"windows":[{"from":480,"to":1320}]})
    );
    // What of a choice lies at night is left out.
    let hours =
        r#"{"hours":{"on":true,"windows":[{"from":420,"to":600},{"from":1080,"to":1440}]}}"#;
    let (_, answer) = from_app(&router, "PUT", path, true, hours).await;
    assert_eq!(
        answer["hours"]["windows"],
        json!([{"from":480,"to":600},{"from":1080,"to":1320}])
    );
}

#[tokio::test]
async fn a_connected_app_gets_photos_from_the_server_and_never_a_path() {
    let root = tempfile::tempdir().unwrap();
    let archive = Uuid::new_v4();
    std::fs::write(root.path().join(ARCHIVE_SENTINEL), archive.to_string()).unwrap();
    std::fs::create_dir(root.path().join("fixture")).unwrap();
    std::fs::write(root.path().join("fixture/other.jpg"), b"other bytes").unwrap();
    std::fs::write(root.path().join("fixture/photo.jpg"), PHOTO).unwrap();
    let router = |originals| {
        let fake = Arc::new(Fake::default());
        library_router(AppLibrary {
            agents: fake.clone(),
            library: fake.clone(),
            captions: fake.clone(),
            board: Arc::new(NoBoard),
            health: fake,
            updates: Updates::default(),
            originals,
            faces: FacesDrawn::default(),
        })
    };
    let with_archive = router(Some(Originals::new(FilesystemArchive {
        staging_root: root.path().into(),
        archive_root: root.path().into(),
        archive_uuid: archive,
        require_mount: false,
    })));
    let get = async |path: &str, key| from_app(&with_archive, "GET", path, key, "").await;
    let (sample, photo) = ("/api/v1/photos/sample", "/api/v1/photos/7/file");
    assert_eq!(get("/api/v1/photos/sample?count=2", false).await.0, 401);
    assert_eq!(get(photo, false).await.0, 401);
    assert_eq!(
        get("/api/v1/photos/sample?count=2", true).await,
        (200, json!({"photos":[1,2]}))
    );
    for wrong in ["", "?count=0", "?count=3001", "?count=x", "?count=1&x=1"] {
        assert_eq!(
            get(&format!("{sample}{wrong}"), true).await.0,
            422,
            "{wrong}"
        );
    }

    let token = security::derive_agent_token(SECRET, COMPUTER, COMPUTER);
    let request = Request::get(photo)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let answer = with_archive.clone().oneshot(request).await.unwrap();
    assert_eq!(answer.status(), 200);
    let sha256 = hash_bytes(PHOTO).unwrap().sha256;
    assert_eq!(answer.headers()["x-content-sha256"], sha256);
    assert_eq!(answer.headers()["etag"], format!("\"{sha256}\""));
    assert_eq!(
        to_bytes(answer.into_body(), 100).await.unwrap().as_ref(),
        PHOTO
    );

    for (path, code) in [
        ("/api/v1/photos/9/file", "not_found"),
        ("/api/v1/photos/x/file", "not_found"),
        ("/api/v1/photos/8/file", "photo_changed"),
    ] {
        let (status, answer) = get(path, true).await;
        assert_eq!((status, &answer["code"]), (404, &json!(code)), "{path}");
    }
    let waits = "/api/v1/captions/waiting";
    assert_eq!(get(waits, false).await.0, 401);
    let (status, page) = get(waits, true).await;
    assert_eq!((status, &page["archive"]), (200, &json!(archive)));
    assert_eq!(page["photos"][0]["photo"], 7);
    assert_eq!(page["photos"][0]["identity"]["sha256"], sha256);
    assert_eq!(page["photos"][0].get("request"), None);
    let last = get("/api/v1/captions/waiting?before=7", true).await;
    assert_eq!(last.1["photos"], json!([]));
    let asked = get("/api/v1/captions/waiting?asked=true", true).await;
    assert_eq!((asked.0, &asked.1["photos"]), (200, &json!([])));
    assert_eq!(get("/api/v1/captions/waiting?before=x", true).await.0, 422);
    // The archive is not there, or it is another one.
    std::fs::write(root.path().join(ARCHIVE_SENTINEL), "other").unwrap();
    let (status, answer) = get(photo, true).await;
    assert_eq!(
        (status, &answer["code"]),
        (503, &json!("photos_unavailable"))
    );
    for path in [photo, "/api/v1/photos/sample?count=2"] {
        assert_eq!(from_app(&router(None), "GET", path, true, "").await.0, 503);
    }
}

#[tokio::test]
async fn a_connected_app_claims_a_photo_and_says_what_became_of_it() {
    let fake = Arc::new(Fake::default());
    let router = library_router(AppLibrary {
        agents: fake.clone(),
        library: fake.clone(),
        captions: fake.clone(),
        board: Arc::new(NoBoard),
        health: fake.clone(),
        updates: Updates::default(),
        originals: None,
        faces: FacesDrawn::default(),
    });
    let (claim, finish) = (
        "/api/v1/photos/7/caption/claim",
        "/api/v1/photos/7/caption/finish",
    );
    let writer = r#"{"provider":"ollama","model":"fixture:1","recipe":"sdxl-en-pair-v1"}"#;
    let refused = json!({"ticket":COMPUTER,"outcome":{"refused":{"reason":"format_long"}}});
    let refused = refused.to_string();
    for (path, body) in [(claim, writer), (finish, &refused)] {
        assert_eq!(from_app(&router, "POST", path, false, body).await.0, 401);
        assert_eq!(from_app(&router, "POST", path, true, "{}").await.0, 422);
    }
    // A hosted model has one recipe, and a name is a name.
    for wrong in [
        writer.replace("ollama", "claude"),
        writer.replace("ollama", "other"),
        writer.replace("fixture:1", "a b"),
        writer.replace("pair", "none"),
    ] {
        assert_eq!(from_app(&router, "POST", claim, true, &wrong).await.0, 422);
    }
    fake.calls.lock().unwrap().clear();
    assert_eq!(
        from_app(&router, "POST", claim, true, writer).await,
        (200, json!({"ticket":COMPUTER}))
    );
    assert_eq!(
        from_app(&router, "POST", finish, true, &refused).await,
        (200, json!({"ended":"saved"}))
    );
    let calls: Vec<_> = fake.calls.lock().unwrap().drain(..).collect();
    assert_eq!(calls[1], format!("claim 7 fixture:1 {COMPUTER}"));
    assert_eq!(calls[3], r#"finish 7 {"refused":{"reason":"format_long"}}"#);
    fake.stale.store(true, Ordering::SeqCst);
    assert_eq!(
        from_app(&router, "POST", claim, true, writer).await,
        (200, json!({"ticket":null}))
    );
}
