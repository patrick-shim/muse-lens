//! What the routes refuse and answer, against invented repositories. The repositories
//! themselves are checked by `muselens-postgres/tests/web_views.rs`.
mod archive_check;
mod chosen;
mod cleanup;
mod compact_http;
mod computers;
mod faces;
mod gallery;
mod library;
mod maintenance;
mod operator;
mod settings;
mod speed;

use super::*;
use async_trait::async_trait;
use axum::{Router, body::Body, body::to_bytes, http::Request, http::header};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use muselens_core::{
    Error, Result,
    base::{
        hours::Hours,
        security::{self, SESSION_COOKIE},
    },
    captions::training::Outcome,
    collection::pace::{Logins, Speed},
    computers::board::{Asker, ComputerBoard},
    contracts::agents::*,
    contracts::captions::{CaptionClaimWish, CaptionEnd, CaptionOffer},
    contracts::orders::{ComputerOrder, ComputerSaid, GivenOrder, LastOrder, SayState},
    contracts::web::{
        CaptionCounts, ComputerNow, ComputerWork, ComputersNow, Faces, HealthPart, HealthTone,
        HoursState, LargerPhotos, PartHealth, PhotoChoice, PhotoChoiceChange, PhotoChoiceState,
        PhotoSample, Profile, ProfilePage, ProfilePriority, ProfileState, Progress, ServerHealth,
        SkippedPage, SpeedChange, SpeedState, TodayCounts,
    },
    services::{
        control::{
            AdminSession, AdminSessions, Agents, AuthenticatedAgent, AuthenticationMode,
            MutationReply,
        },
        web_views::{
            Caller, CaptionWork, Change, ChangeOutcome, HealthReader, KeptPhoto, LibraryOverview,
            ProfileFilter, WatchKind, Watermarks,
        },
    },
};
use muselens_media::{
    base::bytes::hash_bytes,
    storage::{ARCHIVE_SENTINEL, FilesystemArchive},
};
use serde_json::{Value, json};
use std::{
    sync::{Mutex, atomic::AtomicUsize, atomic::Ordering},
    time::Duration,
};
use tower::ServiceExt;
use uuid::Uuid;

const SECRET: &[u8] = b"0123456789012345678901234567890123456789";
const PHOTO: &[u8] = b"the bytes of a photo";
const ORIGIN: &str = "https://admin.invalid";

#[derive(Default)]
struct Fake {
    signed_out: std::sync::atomic::AtomicBool,
    calls: Mutex<Vec<String>>,
    callers: Mutex<Vec<String>>,
    stale: std::sync::atomic::AtomicBool,
    readings: AtomicUsize,
}

#[async_trait]
impl AdminSessions for Fake {
    async fn create_admin_session(&self, _: &str, _: &str, _: DateTime<Utc>) -> Result<()> {
        Ok(())
    }
    async fn admin_session(&self, _: &str) -> Result<Option<AdminSession>> {
        Ok(
            (!self.signed_out.load(Ordering::SeqCst)).then(|| AdminSession {
                username: "fixture-admin".into(),
                expires_at: Utc::now(),
            }),
        )
    }
    async fn revoke_admin_session(&self, _: &str) -> Result<()> {
        Ok(())
    }
    async fn admin_password_changed(&self, _: &str) -> Result<()> {
        Ok(())
    }
}

fn profile() -> Profile {
    Profile {
        id: 7,
        username: "fixture".into(),
        folder: Some("fixture".into()),
        state: ProfileState::On,
        priority: ProfilePriority::Normal,
        version: 3,
        last_check: None,
        photos: 0,
        work: None,
    }
}

impl Fake {
    fn changed(&self, change: Change<'_>, call: String) -> Result<ChangeOutcome> {
        self.callers.lock().unwrap().push(match change.caller {
            Caller::Session(_) => "Session".into(),
            Caller::App(id) => format!("App({id})"),
        });
        self.calls.lock().unwrap().push(call);
        let profile = Box::new(profile());
        Ok(if self.stale.load(Ordering::SeqCst) {
            ChangeOutcome::Changed(profile)
        } else {
            ChangeOutcome::Done(profile)
        })
    }
}

#[async_trait]
impl ProfileDirectory for Fake {
    async fn page(&self, filter: &ProfileFilter) -> Result<ProfilePage> {
        self.calls.lock().unwrap().push(format!(
            "page {} {:?} {:?}",
            filter.search, filter.state, filter.cursor
        ));
        Ok(ProfilePage {
            profiles: vec![profile()],
            total: 1,
            next_cursor: None,
        })
    }
    async fn create(
        &self,
        change: Change<'_>,
        username: &str,
        folder: &str,
    ) -> Result<ChangeOutcome> {
        self.changed(change, format!("create {username} {folder}"))
    }
    async fn update(
        &self,
        change: Change<'_>,
        id: i64,
        version: i64,
        username: &str,
        folder: &str,
    ) -> Result<ChangeOutcome> {
        self.changed(change, format!("update {id} {version} {username} {folder}"))
    }
    async fn set_on(
        &self,
        change: Change<'_>,
        id: i64,
        version: i64,
        on: bool,
    ) -> Result<ChangeOutcome> {
        self.changed(change, format!("set_on {id} {version} {on}"))
    }
    async fn archive(&self, change: Change<'_>, id: i64, version: i64) -> Result<ChangeOutcome> {
        self.changed(change, format!("archive {id} {version}"))
    }
    async fn restore(&self, change: Change<'_>, id: i64, version: i64) -> Result<ChangeOutcome> {
        self.changed(change, format!("restore {id} {version}"))
    }
    async fn prioritize(
        &self,
        change: Change<'_>,
        id: i64,
        version: i64,
        priority: ProfilePriority,
    ) -> Result<ChangeOutcome> {
        self.changed(change, format!("prioritize {id} {version} {priority:?}"))
    }
    async fn skipped(&self, id: i64, cursor: Option<&str>) -> Result<SkippedPage> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("skipped {id} {cursor:?}"));
        Ok(SkippedPage {
            posts: Vec::new(),
            total: 0,
            next_cursor: None,
        })
    }
    async fn ask_again(
        &self,
        change: Change<'_>,
        id: i64,
        posts: &[String],
    ) -> Result<ChangeOutcome> {
        self.changed(change, format!("ask_again {id} {posts:?}"))
    }
    async fn want_larger(
        &self,
        change: Change<'_>,
        id: i64,
        posts: &[String],
        photos: &LargerPhotos,
    ) -> Result<ChangeOutcome> {
        let width = photos.narrower_than;
        self.changed(change, format!("want_larger {id} {posts:?} {width}"))
    }
    async fn want_photo(
        &self,
        change: Change<'_>,
        id: i64,
        post: &str,
        slide: u32,
    ) -> Result<ChangeOutcome> {
        self.changed(change, format!("want_photo {id} {post} {slide}"))
    }
}

fn photo_choice(choice: PhotoChoice) -> PhotoChoiceState {
    PhotoChoiceState {
        choice,
        any_trace_from: 0.291,
        person_from: 0.4,
    }
}

/// Nobody says anything.
pub(crate) struct NoBoard;
#[async_trait]
impl ComputerBoard for NoBoard {
    async fn say(&self, _: Uuid, _: SayState) -> Result<Option<GivenOrder>> {
        unreachable!()
    }
    async fn order(&self, _: Uuid, _: Uuid, _: ComputerOrder, _: Asker<'_>) -> Result<()> {
        unreachable!()
    }
    fn said(&self, _: Uuid) -> Option<ComputerSaid> {
        None
    }
    fn last_order(&self, _: Uuid) -> Option<LastOrder> {
        None
    }
    fn mark(&self) -> String {
        String::new()
    }
}

#[async_trait]
impl LibraryOverview for Fake {
    async fn computers(&self, asking: Uuid) -> Result<ComputersNow> {
        assert_eq!(asking, COMPUTER);
        let one = |id, name: &str| ComputerNow {
            id,
            name: name.into(),
            own: id == asking,
            online: true,
            last_seen: None,
            waiting: None,
            work: None,
            said: None,
            ordered: None,
        };
        let work = ComputerWork {
            username: "sample.account".into(),
            folder: "Sample".into(),
            reason: None,
            until: None,
            post: Some(3),
            posts: Some(350),
        };
        let busy = ComputerNow {
            work: Some(work),
            ..one(Uuid::from_u128(7), "Fixture PC")
        };
        Ok(ComputersNow {
            computers: vec![one(asking, "Fixture Mac"), busy],
        })
    }
    async fn caption_counts(&self) -> Result<CaptionCounts> {
        Ok(CaptionCounts {
            waiting: 12,
            written_today: 3,
        })
    }
    async fn photo_choice(&self) -> Result<PhotoChoiceState> {
        Ok(photo_choice(PhotoChoice::Person))
    }
    async fn choose_photos(
        &self,
        change: &PhotoChoiceChange,
        actor: &str,
    ) -> Result<PhotoChoiceState> {
        change.validate(0.4)?;
        if self.stale.load(Ordering::SeqCst) {
            return Err(Error::conflict("Active work"));
        }
        self.calls
            .lock()
            .unwrap()
            .push(format!("{:?} {actor}", change.choice));
        Ok(PhotoChoiceState {
            any_trace_from: change.any_trace_from.unwrap_or(0.291),
            ..photo_choice(change.choice)
        })
    }
    async fn speed(&self, computer: Option<Uuid>) -> Result<SpeedState> {
        let hours = HoursState::new(library::hours_of(computer), library::MORNING);
        Ok(SpeedState::new(Speed::default(), hours, Logins::default()))
    }
    async fn change_speed(
        &self,
        change: &SpeedChange,
        actor: &str,
        _: Option<Uuid>,
    ) -> Result<SpeedState> {
        let hours = change.hours_after(library::split_hours(), 0, None)?;
        let speed = change.speed.unwrap_or_default();
        self.calls.lock().unwrap().push(match change.count {
            Some(_) => format!("{speed:?} anew {actor}"),
            None => format!("{speed:?} {actor}"),
        });
        let hours = HoursState::new(hours.unwrap_or_else(library::split_hours), 0);
        Ok(SpeedState::new(speed, hours, Logins::default()))
    }
    async fn photo_sample(&self, _: Uuid, count: u16) -> Result<PhotoSample> {
        Ok(PhotoSample {
            photos: (1..=i64::from(count)).collect(),
        })
    }
    async fn kept_photo(&self, _: Uuid, photo: i64) -> Result<Option<KeptPhoto>> {
        let place = |name: &str| ("fixture".to_owned(), name.to_owned());
        let places = match photo {
            // The second copy is good.
            7 => vec![place("other.jpg"), place("photo.jpg")],
            8 => vec![place("other.jpg"), place("gone.jpg")],
            10 => {
                return Ok(Some(KeptPhoto {
                    identity: hash_bytes(&faces::photo())?,
                    places: vec![place("face.png")],
                }));
            }
            _ => return Ok(None),
        };
        let identity = hash_bytes(PHOTO)?;
        Ok(Some(KeptPhoto { identity, places }))
    }
    async fn faces(&self, _: Uuid) -> Result<Faces> {
        faces::chosen()
    }
}

/// Photo 7 waits, and only one computer may have it.
#[async_trait]
impl CaptionWork for Fake {
    async fn waiting(&self, computer: Uuid, _: Uuid, before: i64) -> Result<Vec<CaptionOffer>> {
        assert_eq!(computer, COMPUTER);
        let offer = CaptionOffer {
            photo: 7,
            identity: hash_bytes(PHOTO)?,
            person_checked: true,
            request: None,
            captioned: false,
        };
        Ok(if before > 7 { vec![offer] } else { Vec::new() })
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

#[async_trait]
impl HealthReader for Fake {
    async fn health(&self) -> Result<ServerHealth> {
        if self.stale.load(Ordering::SeqCst) {
            return Err(Error::database_away());
        }
        Ok(ServerHealth {
            parts: vec![PartHealth {
                part: HealthPart::Backup,
                tone: HealthTone::Ok,
                text: "Fixture.".into(),
                at: None,
            }],
            problems: Vec::new(),
        })
    }
}

#[async_trait]
impl ProgressReader for Fake {
    async fn progress(&self) -> Result<Progress> {
        Ok(Progress {
            running: Vec::new(),
            waiting: Vec::new(),
            waiting_total: 0,
            problems: Vec::new(),
            health: Vec::new(),
            today: TodayCounts {
                photos_saved: 0,
                photos_without_person: 0,
                photos_failed: 0,
                profiles_finished: 0,
            },
            computers: Vec::new(),
        })
    }
    /// The second reading differs from the first.
    async fn watermarks(&self) -> Result<Watermarks> {
        let reading = self.readings.fetch_add(1, Ordering::SeqCst).min(1);
        Ok(Watermarks::from([(
            (WatchKind::Profile, "7".to_owned()),
            reading.to_string(),
        )]))
    }
}

struct Fixture {
    fake: Arc<Fake>,
    router: Router,
    stop: watch::Sender<bool>,
}

fn fixture() -> Fixture {
    fixture_with(1)
}

fn state(fake: Arc<Fake>, streams: usize) -> (WebV1State, watch::Sender<bool>) {
    let (stop, stopped) = watch::channel(false);
    let state = WebV1State {
        sign_in: Arc::new(crate::sign_in::tests::with(
            fake.clone(),
            "fixture-admin",
            "fixture-admin-secret",
            SECRET,
        )),
        addresses: Addresses {
            home: "http://127.0.0.1:8081".into(),
            outside: Some(ORIGIN.into()),
            all_outside: false,
        },
        profiles: fake.clone(),
        progress: fake.clone(),
        settings: fake.clone(),
        updates: Updates::default(),
        maintenance: fake,
        phones: crate::phones::tests::none(),
        stop: stopped,
        streams: Arc::new(Semaphore::new(streams)),
        reading: Default::default(),
    };
    (state, stop)
}

fn fixture_with(streams: usize) -> Fixture {
    let fake = Arc::new(Fake::default());
    let (state, stop) = state(fake.clone(), streams);
    Fixture {
        fake,
        router: routes()
            .with_state(state.clone())
            .merge(home_routes().with_state(state)),
        stop,
    }
}

fn cookie_header() -> String {
    format!("{SESSION_COOKIE}=browser-token")
}
fn token() -> String {
    security::csrf_for_session(SECRET, "browser-token")
}

/// What a request carries besides its method, path and body.
#[derive(Clone)]
struct Sent {
    session: bool,
    csrf: Option<String>,
    origin: &'static str,
}
impl Default for Sent {
    fn default() -> Self {
        Self {
            session: true,
            csrf: Some(token()),
            origin: ORIGIN,
        }
    }
}

async fn send(router: &Router, method: &str, path: &str, sent: Sent, body: &str) -> (u16, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::ORIGIN, sent.origin)
        .header(header::CONTENT_TYPE, "application/json");
    if sent.session {
        request = request.header(header::COOKIE, cookie_header());
    }
    if let Some(csrf) = sent.csrf {
        request = request.header("x-csrf-token", csrf);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap();
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

const CHANGES: [(&str, &str); 11] = [
    ("POST", "/web/v1/profiles"),
    ("PUT", "/web/v1/profiles/7"),
    ("POST", "/web/v1/profiles/7/pause"),
    ("POST", "/web/v1/profiles/7/resume"),
    ("POST", "/web/v1/profiles/7/archive"),
    ("POST", "/web/v1/profiles/7/restore"),
    ("POST", "/web/v1/profiles/7/priority"),
    ("POST", "/web/v1/profiles/7/skipped/retry"),
    ("POST", "/web/v1/app-settings"),
    ("POST", "/web/v1/update/agree"),
    ("POST", "/web/v1/maintenance"),
];

/// The last three have their own tests.
const PROFILE_CHANGES: &[(&str, &str)] = CHANGES.split_at(CHANGES.len() - 3).0;

fn content(method: &str, path: &str, request_id: Option<&str>) -> String {
    let mut body = match (method, path) {
        ("POST", path) if path.ends_with("/profiles") => {
            json!({"username":"fixture","folder":"f"})
        }
        ("POST", path) if path.ends_with("/priority") => json!({"version":3,"priority":"high"}),
        ("POST", path) if path.ends_with("/retry") => json!({"posts":["Abc_1"]}),
        ("POST", "/web/v1/update/agree") => json!({"build":161}),
        ("POST", "/web/v1/app-settings") => json!({"settings":{"theme":"dark"}}),
        ("POST", "/web/v1/maintenance") => json!({"stop":true}),
        ("PUT", _) => json!({"version":3,"username":"fixture","folder":"f"}),
        _ => json!({"version":3}),
    };
    if let Some(id) = request_id {
        body["request_id"] = json!(id);
    }
    body.to_string()
}

const REQUEST: &str = "11111111-2222-4333-8444-555555555555";

#[tokio::test]
async fn each_change_needs_a_session_its_token_its_origin_and_a_request_id() {
    let f = fixture();
    for (method, path) in CHANGES {
        let good = content(method, path, Some(REQUEST));
        for (sent, body, status, code) in [
            (
                Sent {
                    session: false,
                    ..Sent::default()
                },
                good.clone(),
                401,
                "unauthorized",
            ),
            (
                Sent {
                    csrf: None,
                    ..Sent::default()
                },
                good.clone(),
                403,
                "invalid_csrf",
            ),
            (
                Sent {
                    csrf: Some("wrong".into()),
                    ..Sent::default()
                },
                good.clone(),
                403,
                "invalid_csrf",
            ),
            (
                Sent {
                    origin: "https://attacker.invalid",
                    ..Sent::default()
                },
                good.clone(),
                403,
                "invalid_csrf",
            ),
            (
                Sent::default(),
                content(method, path, None),
                422,
                "invalid_request",
            ),
            (
                Sent::default(),
                content(method, path, Some("00000000-0000-0000-0000-000000000000")),
                422,
                "invalid_request",
            ),
            // A key twice and a key nobody asked for.
            (
                Sent::default(),
                format!("{{\"request_id\":\"{REQUEST}\",{}", &good[1..]),
                422,
                "invalid_request",
            ),
            (
                Sent::default(),
                format!("{{\"extra\":1,{}", &good[1..]),
                422,
                "invalid_request",
            ),
        ] {
            let (got, answer) = send(&f.router, method, path, sent, &body).await;
            assert_eq!(
                (got, &answer["code"]),
                (status, &json!(code)),
                "{method} {path} {body}"
            );
            assert_eq!(answer["retryable"], json!(false));
        }
    }
    assert!(f.fake.calls.lock().unwrap().is_empty());
    for (method, path) in PROFILE_CHANGES {
        let (status, answer) = send(
            &f.router,
            method,
            path,
            Sent::default(),
            &content(method, path, Some(REQUEST)),
        )
        .await;
        let created = *path == "/web/v1/profiles";
        assert_eq!(status, if created { 201 } else { 200 }, "{path}");
        assert_eq!(answer["version"], json!(3));
    }
    assert_eq!(
        *f.fake.calls.lock().unwrap(),
        [
            "create fixture f",
            "update 7 3 fixture f",
            "set_on 7 3 false",
            "set_on 7 3 true",
            "archive 7 3",
            "restore 7 3",
            "prioritize 7 3 High",
            "ask_again 7 [\"Abc_1\"]"
        ]
    );
}

#[tokio::test]
async fn one_photo_of_one_post_can_be_asked_for() {
    let f = fixture();
    let ask = async |posts: Value, slide: Value| {
        let body = json!({"request_id":REQUEST,"posts":posts,"slide":slide}).to_string();
        let path = "/web/v1/profiles/7/skipped/retry";
        send(&f.router, "POST", path, Sent::default(), &body)
            .await
            .0
    };
    assert_eq!(ask(json!(["Abc_1"]), json!(3)).await, 200);
    for posts in [json!([]), json!(["Abc_1", "Abc_2"])] {
        assert_eq!(ask(posts, json!(3)).await, 422);
    }
    assert_eq!(ask(json!(["Abc_1"]), json!(-1)).await, 422);
    assert_eq!(*f.fake.calls.lock().unwrap(), ["want_photo 7 Abc_1 3"]);
}

#[tokio::test]
async fn larger_photos_can_be_asked_for() {
    let f = fixture();
    let ask = async |mut body: Value| {
        body["request_id"] = json!(REQUEST);
        let path = "/web/v1/profiles/7/skipped/retry";
        send(&f.router, "POST", path, Sent::default(), &body.to_string())
            .await
            .0
    };
    let larger = json!({"narrower_than":1440,"since":"2026-12-26T00:00:00Z"});
    assert_eq!(ask(json!({"posts":[],"larger":larger})).await, 200);
    for wrong in [
        json!({"posts":["Abc_1"],"slide":3,"larger":larger}),
        json!({"posts":[],"larger":{"narrower_than":1440}}),
        json!({"posts":[],"larger":{"narrower_than":-1,"since":"2026-12-26T00:00:00Z"}}),
    ] {
        assert_eq!(ask(wrong).await, 422);
    }
    assert_eq!(*f.fake.calls.lock().unwrap(), ["want_larger 7 [] 1440"]);
}

#[tokio::test]
async fn an_old_version_answers_with_the_present_profile() {
    let f = fixture();
    f.fake.stale.store(true, Ordering::SeqCst);
    for (method, path) in &PROFILE_CHANGES[1..] {
        let (status, answer) = send(
            &f.router,
            method,
            path,
            Sent::default(),
            &content(method, path, Some(REQUEST)),
        )
        .await;
        assert_eq!(status, 409);
        assert_eq!(answer["code"], "profile_changed");
        assert_eq!(answer["profile"]["version"], json!(3));
    }
}

#[tokio::test]
async fn reading_needs_a_session_and_takes_known_questions_only() {
    let f = fixture();
    let signed_out = Sent {
        session: false,
        ..Sent::default()
    };
    for path in [
        "/web/v1/session",
        "/web/v1/profiles",
        "/web/v1/profiles/7/skipped",
        "/web/v1/progress",
        "/web/v1/events",
        "/web/v1/app-settings",
        "/web/v1/app-settings/history?name=theme",
    ] {
        let (status, answer) = send(&f.router, "GET", path, signed_out.clone(), "").await;
        assert_eq!(
            (status, &answer["code"]),
            (401, &json!("unauthorized")),
            "{path}"
        );
    }
    let (status, answer) = send(&f.router, "GET", "/web/v1/session", Sent::default(), "").await;
    assert_eq!((status, &answer["csrf_token"]), (200, &json!(token())));
    let (status, _) = send(
        &f.router,
        "GET",
        "/web/v1/profiles?q=%ED%95%98%EB%A3%A8&state=paused&cursor=1.2",
        Sent::default(),
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        f.fake.calls.lock().unwrap().last().unwrap(),
        "page 하루 Some(Paused) Some(\"1.2\")"
    );
    let path = "/web/v1/profiles/7/skipped?cursor=12";
    let (status, page) = send(&f.router, "GET", path, Sent::default(), "").await;
    assert_eq!((status, &page["posts"]), (200, &json!([])));
    assert_eq!(
        f.fake.calls.lock().unwrap().last().unwrap(),
        "skipped 7 Some(\"12\")"
    );
    for query in ["?state=gone", "?other=1", "?q=a&q=b", "/7/skipped?q=a"] {
        let path = format!("/web/v1/profiles{query}");
        let (status, _) = send(&f.router, "GET", &path, Sent::default(), "").await;
        assert_eq!(status, 422, "{query}");
    }
}

/// Any key is good, and the computer it names is the caller.
#[async_trait]
impl Agents for Fake {
    async fn authenticate_agent(
        &self,
        id: Uuid,
        _: &str,
        mode: AuthenticationMode,
    ) -> Result<AuthenticatedAgent> {
        if self.signed_out.load(Ordering::SeqCst) {
            return Err(Error::unauthorized("Agent authentication failed."));
        }
        self.calls.lock().unwrap().push(
            match mode {
                AuthenticationMode::ReadOnly => "ReadOnly",
                AuthenticationMode::RecordUse => "RecordUse",
            }
            .into(),
        );
        Ok(AuthenticatedAgent {
            id,
            name: "Fixture Mac".into(),
            os_name: "macos".into(),
            protocol_version: 1,
            capabilities: json!({}),
        })
    }
    async fn enroll_agent(&self, _: &EnrollmentRequest, _: Uuid) -> Result<EnrollmentResponse> {
        unreachable!()
    }
    async fn agent_runs(&self, _: Uuid, _: &str) -> Result<()> {
        unreachable!()
    }
    async fn heartbeat_agent(
        &self,
        _: Uuid,
        _: &AgentHeartbeatRequest,
        _: Uuid,
    ) -> Result<MutationReply<AgentHeartbeatResponse>> {
        unreachable!()
    }
    async fn reconcile_idempotency(
        &self,
        _: Uuid,
        _: &IdempotencyReconcileRequest,
    ) -> Result<IdempotencyReconcileResponse> {
        unreachable!()
    }
}

const COMPUTER: Uuid = Uuid::from_u128(0x90000000_0000_4000_8000_000000000001);

async fn from_app(
    router: &Router,
    method: &str,
    path: &str,
    key: bool,
    body: &str,
) -> (u16, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    if key {
        let token = security::derive_agent_token(SECRET, COMPUTER, COMPUTER);
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    } else {
        // An administrator's cookie opens nothing here.
        request = request.header(header::COOKIE, cookie_header());
    }
    let request = request.body(Body::from(body.to_owned())).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn a_connected_app_changes_profiles_with_its_own_key_and_nothing_else() {
    let fake = Arc::new(Fake::default());
    let router = app_router(AppProfiles {
        agents: fake.clone(),
        profiles: fake.clone(),
    });
    let list = "/api/v1/profiles";
    let requests = || {
        PROFILE_CHANGES.iter().map(|(method, path)| {
            let body = content(method, path, Some(REQUEST));
            (*method, path.replace("/web/v1", "/api/v1"), body)
        })
    };
    for (method, path, body) in requests() {
        let (status, answer) = from_app(&router, method, &path, false, &body).await;
        assert_eq!((status, &answer["code"]), (401, &json!("unauthorized")));
    }
    assert_eq!(from_app(&router, "GET", list, false, "").await.0, 401);
    assert!(fake.calls.lock().unwrap().is_empty());

    let (status, answer) = from_app(&router, "GET", list, true, "").await;
    assert_eq!((status, &answer["total"]), (200, &json!(1)));
    assert_eq!(answer["profiles"][0]["priority"], "normal");
    for (method, path, body) in requests() {
        let (status, answer) = from_app(&router, method, &path, true, &body).await;
        assert_eq!(status, if path == list { 201 } else { 200 }, "{path}");
        assert_eq!(answer["version"], json!(3));
    }
    let app = format!("App({COMPUTER})");
    let calls: Vec<String> = std::mem::take(&mut *fake.calls.lock().unwrap());
    assert_eq!(
        calls,
        [
            "ReadOnly",
            "page  None None",
            "RecordUse",
            "create fixture f",
            "RecordUse",
            "update 7 3 fixture f",
            "RecordUse",
            "set_on 7 3 false",
            "RecordUse",
            "set_on 7 3 true",
            "RecordUse",
            "archive 7 3",
            "RecordUse",
            "restore 7 3",
            "RecordUse",
            "prioritize 7 3 High",
            "RecordUse",
            "ask_again 7 [\"Abc_1\"]"
        ]
    );
    let callers = std::mem::take(&mut *fake.callers.lock().unwrap());
    assert_eq!(callers, vec![app; PROFILE_CHANGES.len()]);

    // No other page of the administration answers the key.
    for path in [
        "/web/v1/progress",
        "/web/v1/profiles",
        "/web/v1/overview",
        "/api/v1/profiles/7",
    ] {
        let status = from_app(&router, "GET", path, true, "").await.0;
        assert!(status == 404 || status == 405, "{path} {status}");
    }
    let f = fixture();
    for path in ["/web/v1/progress", "/web/v1/profiles"] {
        let mut signed_out = Request::builder().uri(path);
        let token = security::derive_agent_token(SECRET, COMPUTER, COMPUTER);
        signed_out = signed_out.header(header::AUTHORIZATION, format!("Bearer {token}"));
        let request = signed_out.body(Body::empty()).unwrap();
        let status = f.router.clone().oneshot(request).await.unwrap().status();
        assert_eq!(status, 401, "{path}");
    }
    // A key that was taken back.
    fake.signed_out.store(true, Ordering::SeqCst);
    assert_eq!(from_app(&router, "GET", list, true, "").await.0, 401);
}

async fn open(router: &Router, path: &str, session: bool) -> axum::response::Response {
    let mut request = Request::builder().uri(path);
    if session {
        request = request.header(header::COOKIE, cookie_header());
    }
    router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn a_screen_needs_a_session_and_leads_back_after_signing_in() {
    let f = fixture();
    for path in [
        "/app",
        "/app/profiles",
        "/app/progress",
        "/app/progress?a=%EB%82%98&b=1",
    ] {
        let answer = open(&f.router, path, false).await;
        let next: String = url::form_urlencoded::byte_serialize(path.as_bytes()).collect();
        assert_eq!(answer.status().as_u16(), 303, "{path}");
        assert_eq!(
            answer.headers()[header::LOCATION],
            format!("/login?next={next}").as_str()
        );
        let answer = open(&f.router, path, true).await;
        assert_eq!(answer.status().as_u16(), 200, "{path}");
    }
}

#[tokio::test]
async fn every_file_a_screen_names_is_served() {
    let f = fixture();
    let page = open(&f.router, "/app", true).await;
    let page = to_bytes(page.into_body(), 65536).await.unwrap();
    let page = std::str::from_utf8(&page).unwrap();
    let mut named = 0;
    for part in page
        .split('"')
        .filter(|part| part.starts_with("/app/assets/"))
    {
        // Files are public: they hold nothing of the owner's.
        let answer = open(&f.router, part, false).await;
        assert_eq!(answer.status().as_u16(), 200, "{part}");
        named += 1;
    }
    assert_eq!(named, 4, "two icons, style and script");
    for path in ["/app/phone.js", "/app/phone.webmanifest"] {
        let answer = open(&f.router, path, false).await;
        assert_eq!(answer.status().as_u16(), 200, "{path}");
        let text = to_bytes(answer.into_body(), 65536).await.unwrap();
        let text = String::from_utf8(text.to_vec()).unwrap();
        let icons: Vec<_> = text
            .split(['"', '`'])
            .filter(|part| part.starts_with("/app/assets/"))
            .collect();
        assert!(!icons.is_empty(), "{path}");
        for icon in icons {
            let answer = open(&f.router, icon, false).await;
            assert_eq!(answer.status().as_u16(), 200, "{icon}");
        }
    }
    for path in ["/app/assets/missing.js", "/app/assets/..%2Findex.html"] {
        assert_eq!(open(&f.router, path, false).await.status().as_u16(), 404);
    }
}

fn events_request() -> Request<Body> {
    Request::builder()
        .uri("/web/v1/events")
        .header(header::COOKIE, cookie_header())
        .body(Body::empty())
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn the_stream_names_what_changed_and_ends_with_the_service() {
    let f = fixture();
    let response = f.router.clone().oneshot(events_request()).await.unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    // The one place is taken while it is open.
    let second = f.router.clone().oneshot(events_request()).await.unwrap();
    assert_eq!(second.status(), 503);
    // Trying again helps once a page is closed.
    let refusal: Value =
        serde_json::from_slice(&to_bytes(second.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(refusal["retryable"], true);
    let mut body = response.into_body().into_data_stream();
    // Something is sent at once, so that a compressing proxy lets the stream open.
    let started = tokio::time::Instant::now();
    let opening = body.next().await.unwrap().unwrap();
    assert!(std::str::from_utf8(&opening).unwrap().starts_with(':'));
    assert!(started.elapsed() < Duration::from_millis(100));
    let first = body.next().await.unwrap().unwrap();
    assert_eq!(
        std::str::from_utf8(&first).unwrap(),
        "data: {\"kind\":\"profile\",\"id\":\"7\"}\n\n"
    );
    f.stop.send_replace(true);
    let ended = tokio::time::timeout(Duration::from_secs(1), body.next()).await;
    assert!(ended.unwrap().is_none());
    drop(body);
    let again = f.router.clone().oneshot(events_request()).await.unwrap();
    assert_eq!(again.status(), 200);
}

#[tokio::test(start_paused = true)]
async fn the_stream_ends_soon_after_its_session() {
    let f = fixture();
    let response = f.router.clone().oneshot(events_request()).await.unwrap();
    f.fake.signed_out.store(true, Ordering::SeqCst);
    let mut body = response.into_body().into_data_stream();
    let started = tokio::time::Instant::now();
    while body.next().await.is_some() {}
    assert!(started.elapsed() <= Duration::from_secs(30));
}

#[tokio::test(start_paused = true)]
async fn open_pages_share_one_reading_of_the_database() {
    let f = fixture_with(4);
    let mut bodies = Vec::new();
    for _ in 0..4 {
        let response = f.router.clone().oneshot(events_request()).await.unwrap();
        bodies.push(response.into_body().into_data_stream());
    }
    futures_util::future::join_all(bodies.iter_mut().map(|body| async {
        body.next().await.unwrap().unwrap(); // the opening comment
        body.next().await.unwrap().unwrap(); // the change
    }))
    .await;
    // One reading when they opened and one at the change.
    assert_eq!(f.fake.readings.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_phone_is_added_once_tried_and_removed() {
    let f = fixture();
    let sent = |body: Value| {
        let mut body = body;
        body["request_id"] = json!(Uuid::new_v4());
        body.to_string()
    };
    let add = json!({"name":" 아이폰 ","endpoint":"https://web.push.apple.com/abc",
        "p256dh":"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        "auth":"BTBZMqHH6r4Tts7J_aSIgg"});
    for _ in 0..2 {
        let (status, phones) = send(
            &f.router,
            "POST",
            "/web/v1/phones",
            Sent::default(),
            &sent(add.clone()),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(phones["phones"].as_array().unwrap().len(), 1);
        assert_eq!(phones["phones"][0]["name"], "아이폰");
        assert!(!phones.to_string().contains("push.apple.com"));
    }
    let (_, phones) = send(&f.router, "GET", "/web/v1/phones", Sent::default(), "").await;
    assert_eq!(phones["key"], "public");
    let id = phones["phones"][0]["id"].as_str().unwrap();
    let to = |what: &str| format!("/web/v1/phones/{id}/{what}");
    let (status, _) = send(
        &f.router,
        "POST",
        &to("try"),
        Sent::default(),
        &sent(json!({})),
    )
    .await;
    assert_eq!(status, 200);
    let (status, phones) = send(
        &f.router,
        "POST",
        &to("remove"),
        Sent::default(),
        &sent(json!({})),
    )
    .await;
    assert_eq!((status, &phones["phones"]), (200, &json!([])));
    let (status, _) = send(
        &f.router,
        "POST",
        &to("try"),
        Sent::default(),
        &sent(json!({})),
    )
    .await;
    assert_eq!(status, 404);

    let mut elsewhere = add.clone();
    elsewhere["endpoint"] = json!("https://10.0.0.1/abc");
    let (status, _) = send(
        &f.router,
        "POST",
        "/web/v1/phones",
        Sent::default(),
        &sent(elsewhere),
    )
    .await;
    assert_eq!(status, 422);
}

#[tokio::test]
async fn the_password_changes_only_for_whoever_knows_the_one_before() {
    let f = fixture();
    let ask = |current: &str, new: &str| {
        json!({"request_id": REQUEST, "current": current, "new": new}).to_string()
    };
    for (body, status, code) in [
        (
            ask("fixture-admin-secret", "too short"),
            422,
            "password_too_simple",
        ),
        (
            ask("wrong", "a password that is long"),
            403,
            "wrong_password",
        ),
        // This server has no place for another one.
        (
            ask("fixture-admin-secret", "a password that is long"),
            503,
            "service_unavailable",
        ),
    ] {
        let (got, answer) = send(
            &f.router,
            "POST",
            "/web/v1/password",
            Sent::default(),
            &body,
        )
        .await;
        assert_eq!((got, answer["code"].as_str()), (status, Some(code)));
    }
}
