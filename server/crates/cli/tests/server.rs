//! Every command of `muselens server` against a stand-in for the server that keeps count of
//! what it was asked for.
mod common;

use axum::{
    Router,
    body::{Bytes, to_bytes},
    extract::Request,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use common::Page;
use muselens_cli::{Exit, Out, ROUTES};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, Mutex},
};

const JOB: &str = "00000000-0000-4000-8000-000000000001";
const RUNNING: &str = "00000000-0000-4000-8000-000000000002";
const ID: &str = "00000000-0000-4000-8000-000000000003";

#[derive(Default)]
struct Seen {
    routes: BTreeSet<(String, String)>,
    /// Every request that changes something, with its body.
    changes: Vec<(String, String)>,
    /// How many records break a promise.
    broken: u64,
}
type Shared = Arc<Mutex<Seen>>;

fn template(method: &str, path: &str) -> Option<&'static str> {
    let fits = |known: &str| {
        let (known, path): (Vec<_>, Vec<_>) =
            (known.split('/').collect(), path.split('/').collect());
        known.len() == path.len()
            && known
                .iter()
                .zip(path)
                .all(|(known, part)| known.starts_with('{') || *known == part)
    };
    // Words before names, as the server chooses.
    ROUTES
        .iter()
        .filter(|route| route.method == method && fits(route.path))
        .min_by_key(|route| route.path.matches('{').count())
        .map(|route| route.path)
}

fn profile() -> Value {
    json!({"id":7,"username":"fixture","folder":"Fixture","state":"on","priority":"normal",
        "version":3,"photos":12})
}

fn app_settings() -> Value {
    let theme = |value: &str, from: &str| json!({"theme":{"value":value,"from":from}});
    json!({"all":theme("system","default"),"computers":[
        {"id":ID,"name":"Mac","connected":true,"settings":theme("dark","computer")},
        {"id":JOB,"name":"Mac","connected":false,"settings":theme("light","computer")},
        {"id":RUNNING,"name":"PC","connected":true,"settings":theme("system","default")}]})
}

fn computers() -> Value {
    json!({"address":"http://home.invalid","waiting":[{"request":JOB,"digits":"012345","name":"Mac","os_name":"macos",
        "app_version":"0.0.0","asked_at":"2026-01-02T03:04:05Z","until":"2026-01-02T03:14:05Z","known":{"id":ID,"name":"Mac"}}],
        "computers":[{"id":ID,"name":"Mac","os_name":"macos","app_version":"0.0.0","connected":true,"since":"2026-01-02T03:04:05Z",
            "said":{"stands":"working","words":"받는 중","takes":["pause"]},
            "ordered":{"order":"pause","state":"done","at":"2026-01-02T03:04:05Z"}}],
        "installers":[{"os_name":"windows","version":"0.0.0","file":"Setup.exe","bytes":7}]})
}

fn records(broken: u64) -> Value {
    let examples: Vec<_> = (0..broken).map(|post| format!("post {post}")).collect();
    json!({"checked_at":"2026-01-02T03:04:05Z","broken":broken,"checks":[
        {"name":"finished_posts","means":"fixture","broken":broken,"examples":examples}]})
}

fn skipped_post() -> Value {
    json!({"post":"Abc_1","url":"https://www.instagram.com/p/Abc_1/","reason":"download_failed",
        "missing_photos":0,"tries":2,"last_try":"2026-01-02T03:04:05Z","next":"next_run"})
}

fn answer(method: &str, route: &str, query: &str, headers: &HeaderMap) -> Response {
    let ok = |facts: Value| axum::Json(facts).into_response();
    let moved = |to: &'static str| (StatusCode::SEE_OTHER, [("location", to)]).into_response();
    let set = |cookie: &'static str, response: Response| {
        let mut response = response;
        response
            .headers_mut()
            .append("set-cookie", cookie.parse().unwrap());
        response
    };
    match (method, route) {
        ("GET", "/healthz") => ok(json!({"status":"ok","version":"0.0.0"})),
        ("GET", "/readyz") => ok(json!({"status":"ready"})),
        ("GET", "/login") => set("ig_login_csrf=before; Path=/login", ok(json!({}))),
        ("POST", "/login") => set("ig_control_session=session; Path=/", moved("/")),
        ("GET", "/web/v1/session") => ok(json!({"username":"fixture","csrf_token":"token"})),
        ("GET", "/web/v1/overview") => ok(json!({"active_jobs":2})),
        ("GET", "/web/v1/progress") => ok(json!({"running":[],"waiting":[],"waiting_total":0,
            "problems":[],"today":{"photos_saved":3},"computers":[{"name":"Mac","online":true}]})),
        ("GET", "/web/v1/events") => {
            ([("content-type", "text/event-stream")], ": open\n\n").into_response()
        }
        ("GET", "/web/v1/profiles") if query.contains("cursor=") || query.contains("archived") => {
            ok(json!({"profiles":[],"total":1}))
        }
        ("GET", "/web/v1/profiles") => {
            ok(json!({"profiles":[profile()],"total":1,"next_cursor":"2"}))
        }
        ("GET", path) if path.ends_with("/skipped") && query.is_empty() => {
            ok(json!({"posts":[skipped_post()],"total":2,"next_cursor":"5"}))
        }
        ("GET", path) if path.ends_with("/skipped") => {
            ok(json!({"posts":[skipped_post()],"total":2}))
        }
        ("GET", "/web/v1/profiles/records") | ("PUT", "/web/v1/profiles/{id}/settings") => ok(
            json!({"profiles":[{"id":7,"username":"fixture","folder":"Fixture","enabled":true,
                "display_order":4,"selection_weight":2,"overrides":{"a":1},"row_version":3}]}),
        ),
        ("POST", "/web/v1/profiles/delete/plan") => {
            ok(json!({"can_delete":true,"profiles":[{"username":"fixture"}]}))
        }
        (_, path) if path.starts_with("/web/v1/profiles") => ok(profile()),
        ("GET", "/web/v1/jobs") if query.contains("older=") => ok(json!({"jobs":[
            {"id":RUNNING,"state":"running","can_cancel":true}]})),
        ("GET", "/web/v1/jobs") => ok(json!({"older":"1.x","jobs":[
            {"id":JOB,"state":"paused","can_cancel":true,"pinned_username":"fixture",
                "latest_run_id":null,"configuration_revision_id":4},
            {"id":ID,"state":"queued","can_cancel":true,"queue_cancel_blocker":"unsettled_assets"}]})),
        ("POST", "/web/v1/jobs/cancel" | "/web/v1/jobs/{job_id}/cancel") => {
            ok(json!({"cancelled":1}))
        }
        ("POST", "/web/v1/configuration") => ok(json!({"id":32,"revision_no":3})),
        (_, path) if path.starts_with("/web/v1/configuration") => {
            ok(json!({"document":{"a":1},"revisions":[
            {"id":31,"revision_no":2,"active":true,"document":{"a":1}}]}))
        }
        ("POST", "/web/v1/computers/code") => ok(json!({"code":"one-time"})),
        ("GET" | "POST", "/web/v1/storage") => {
            ok(json!({"archives":[],"locations":[],"diagnostics":null}))
        }
        ("GET" | "POST", "/storage/database") => {
            assert_eq!(headers["host"], "outside.invalid");
            assert_eq!(headers["origin"], "https://outside.invalid");
            set(
                "muselens_database_csrf=setup; Path=/storage/database",
                ok(
                    json!({"csrf":"setup","result":if query.is_empty() {"empty"} else {query},
                    "review_proof":"proof","message":"fixture"}),
                ),
            )
        }
        ("GET", "/web/v1/photos/records") if query.is_empty() => {
            ok(json!({"photos":[{"file_id":9,"filename":"a.jpg","sources":[]}],"before":9}))
        }
        ("GET", "/web/v1/photos/records") => ok(json!({"photos":[],"before":null})),
        ("GET", "/web/v1/photos") if query.contains("cursor=") => ok(json!({"photos":[]})),
        ("GET", "/web/v1/photos") => ok(json!({"next_cursor":"8.0.0.",
            "photos":[{"id":8,"folder":"Fixture","caption":"A blue wall."}]})),
        ("GET", "/web/v1/photos/counts") => ok(json!({"today":1,"all":2})),
        ("GET", "/web/v1/captions/missing") => ok(json!({"photos":3,"reasons":[
            {"reason":"no_person","photos":2},{"reason":"format_short","photos":1}]})),
        ("GET", "/web/v1/photos/folders") => ok(json!({"folders":[
            {"folder":"Fixture","photos":2,"usernames":["fixture"]}]})),
        ("GET", path) if path.ends_with("/original") || path.ends_with("/{size}") => {
            ([("content-type", "image/jpeg")], "picture").into_response()
        }
        (_, path) if path.starts_with("/web/v1/photos/") => ok(
            json!({"id":8,"caption":{"id":3,"text":"A blue wall."},"unwritten":{"reason":"format_short","tries":2},"places":[
                {"place":4,"folder":"Fixture","name":"a.jpg"},{"place":5,"folder":"Old","name":"b.jpg"}]}),
        ),
        ("GET", "/web/v1/duplicates/same") => ok(json!({"total":1,"photos":[{"id":8,"copies":[
            {"place":4,"folder":"Fixture","name":"a.jpg","moving":false},
            {"place":5,"folder":"Old","name":"b.jpg","moving":true}]}]})),
        ("GET", "/web/v1/duplicates/same/plan") => {
            ok(json!({"total":1,"files":1,"bytes":2_000_000,
            "left_out":[{"reason":"several_folders","photos":3}],"photos":[{"id":8,"bytes":2_000_000,
            "keep":{"place":4,"folder":"Fixture","name":"a.jpg"},"trash":[{"place":5,"folder":"Fixture","name":"b.jpg"}]}]}))
        }
        ("GET", "/web/v1/duplicates/similar") if query.contains("cursor=") => {
            ok(json!({"total":2,"groups":[]}))
        }
        ("GET", "/web/v1/duplicates/similar") => ok(json!({"total":2,"next_cursor":"8","groups":[
            {"more":0,"photos":[{"id":8,"width":1440,"folder":"Fixture","name":"a.jpg"}]}]})),
        ("GET", "/web/v1/trash") => ok(json!({"total":1,"bytes":5,"photos":[
            {"place":5,"photo":8,"folder":"Old","name":"b.jpg","bytes":5,
            "only_here":true,"comes_back":true,"moving":false,"deleting":false}]})),
        ("POST", path)
            if path.starts_with("/web/v1/duplicates") || path.starts_with("/web/v1/trash") =>
        {
            ok(json!({"moving":1}))
        }
        (_, path) if path.starts_with("/web/v1/archive-check") => ok(json!({
            "schedule":{"on":false,"every_hours":1,"full_at":180},"full":{"done":0,"of":0},
            "last":{"kind":"quick","asked":true,"ended_at":"2026-01-02T03:04:05Z","report":{
                "files":3,"changes":[{"kind":"moved","path":"New/a.jpg","from":"Old/a.jpg"}],
                "problems":[{"kind":"damaged","path":"Old/b.jpg"}]}},
            "question":{"until":"2026-01-02T03:04:05Z","files":2,"folders":[],"paths":["Old/c.jpg"],"declined":false}})),
        ("GET", path) if path.contains("/computers/installers/") => {
            ([("content-type", "application/octet-stream")], "picture").into_response()
        }
        (_, path) if path.starts_with("/web/v1/computers") => ok(computers()),
        (_, "/web/v1/speed") => ok(json!({"speed":"fast","used":[],
            "counted":{"posts":3,"lists":2,"most_posts":200,"since":"2026-01-02T03:04:05Z"},
            "hours":{"on":true,"windows":[{"from":600,"to":780}],"begin_later":[{"computer":ID,"name":"Mac","opens_at":"2026-01-02T03:04:05Z"}]},
            "offers":[{"speed":"fast","minutes_for_100_posts":30,"posts_a_day":1000}]})),
        (_, "/web/v1/rota") => ok(json!({"on":true,"since":"2026-01-02T03:04:05Z",
            "now":"2026-01-02T04:04:05Z","most":5,"profiles":40,"computers":[
            {"computer":"11111111-2222-4333-8444-555555555555","name":"Mac","silent":false,
             "asked":"2026-01-02T04:00:05Z","last":["sample.before"],
             "turn":{"number":3,"profile":7,"username":"sample.account","since":"2026-01-02T03:30:05Z"},
             "five":[{"id":6,"username":"sample.first","had":true},
                     {"id":7,"username":"sample.account","had":false}]},
            {"computer":"11111111-2222-4333-8444-555555555556","name":"PC","silent":true,
             "asked":"2025-12-29T04:00:05Z","last":[],"five":[]}]})),
        (_, "/web/v1/photo-choice") => {
            ok(json!({"choice":"person","any_trace_from":0.291,"person_from":0.4}))
        }
        ("GET", "/web/v1/audit") => ok(json!({"events":[{"action":"profile.created"}]})),
        ("GET" | "POST", "/web/v1/app-settings") => ok(app_settings()),
        ("POST", "/web/v1/password") => ok(json!({"changed": true})),
        ("GET", "/web/v1/app-settings/history") => ok(json!({"changes":[
            {"number":2,"value":null,"by":ID,"at":"2026-01-02T03:04:05Z"},
            {"number":1,"value":"dark","by":"fixture","at":"2026-01-02T03:04:05Z"}]})),
        ("GET", "/web/v1/phones")
        | ("POST", "/web/v1/phones/{id}/remove" | "/web/v1/phones/{id}/try") => {
            ok(json!({"key":"key","phones":[
                {"id":ID,"name":"아이폰","added_at":"2026-01-02T03:04:05Z","failed":false}]}))
        }
        ("POST", "/web/v1/captions/length") => ok(json!({"tokens":3,"most":65})),
        ("GET" | "POST", "/web/v1/maintenance") => {
            ok(json!({"state":"stopped","left":{"computers":0,"photos":0,"captions":0}}))
        }
        ("GET" | "POST", "/web/v1/update" | "/web/v1/update/agree") => {
            ok(json!({"version":"0.0.0","build":1,"next":{"version":"0.0.1","build":2}}))
        }
        ("POST", _) => moved("/done"),
        _ => panic!("{method} {route}"),
    }
}

async fn serve(seen: Shared) -> String {
    let stand_in = Router::new().fallback(move |request: Request| {
        let seen = Arc::clone(&seen);
        async move {
            let (parts, body) = request.into_parts();
            let method = parts.method.as_str();
            let path = parts.uri.path();
            let query = parts.uri.query().unwrap_or_default();
            let Some(route) = template(method, path) else {
                panic!("unknown route {method} {path}");
            };
            assert_eq!(parts.headers["accept"], "application/json");
            let body: Bytes = to_bytes(body, 65536).await.unwrap();
            let body = String::from_utf8(body.to_vec()).unwrap();
            let public = ["/healthz", "/readyz", "/login", "/storage/database"];
            if !public.contains(&route) {
                assert_eq!(parts.headers["cookie"], "ig_control_session=session");
                assert_eq!(parts.headers["host"], "home.invalid:81");
            }
            if method != "GET" && !public.contains(&route) {
                assert_eq!(parts.headers["origin"], "http://home.invalid:81");
                let sent = parts.headers.get("x-csrf-token");
                assert!(sent.is_some_and(|t| t == "token") || body.contains("csrf_token=token"));
            }
            // The step of the database setup decides what it finds.
            let action = ["save", "initialize"]
                .into_iter()
                .find(|action| body.contains(&format!("action={action}")));
            let query = match action {
                Some("save") => "saved",
                Some(_) => "current",
                None => query,
            };
            let mut seen = seen.lock().unwrap();
            seen.routes.insert((method.to_owned(), route.to_owned()));
            if method != "GET" && !route.starts_with("/log") {
                seen.changes.push((path.to_owned(), body));
            }
            if route == "/web/v1/records-check" {
                return axum::Json(records(seen.broken)).into_response();
            }
            answer(method, route, query, &parts.headers)
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, stand_in).await });
    address
}

struct Terminal {
    address: String,
    folder: tempfile::TempDir,
}

impl Terminal {
    async fn new(seen: Shared) -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("password"), "fixture-password\n").unwrap();
        std::fs::write(folder.path().join("document"), "{\"a\":2}").unwrap();
        Self {
            address: serve(seen).await,
            folder,
        }
    }
    fn file(&self, name: &str) -> String {
        self.folder.path().join(name).display().to_string()
    }
    async fn run(&self, json: bool, command: &str) -> (Exit, String) {
        let mut arguments = vec!["muselens".to_owned(), "server".into()];
        arguments.extend(
            command
                .replace("FOLDER", &self.folder.path().display().to_string())
                .split(' ')
                .map(str::to_owned),
        );
        for (name, value) in [
            ("--address", self.address.clone()),
            ("--home", "http://home.invalid:81".into()),
            ("--outside", "https://outside.invalid".into()),
            ("--username", "fixture".into()),
            ("--password-file", self.file("password")),
            ("--logs-folder", self.file("logs")),
        ] {
            arguments.extend([name.to_owned(), value]);
        }
        if json {
            arguments.push("--json".into());
        }
        let page = Page::default();
        let out = Out::to(Box::new(page.clone()));
        let exit = muselens_cli::run(arguments.into_iter().map(Into::into), out).await;
        let text = String::from_utf8(page.0.lock().unwrap().clone()).unwrap();
        (exit, text)
    }
}

/// One way to use each command. A command that is missing here fails the test below.
const COMMANDS: &[&str] = &[
    "health",
    "report",
    "status",
    "status --until-idle",
    "overview",
    "profiles list",
    "profiles add another --folder Another",
    "profiles edit fixture --folder New",
    "profiles pause @Fixture",
    "profiles resume fixture",
    "profiles archive fixture",
    "profiles restore fixture",
    "profiles priority fixture highest",
    "profiles skipped fixture",
    "profiles retry fixture --post Abc_1",
    "profiles retry fixture --post Abc_1 --slide 3",
    "profiles records",
    "profiles settings fixture --weight 5",
    "profiles delete fixture --yes",
    "jobs list --pages 0",
    "jobs cancel --all-waiting --yes",
    "jobs cancel 00000000-0000-4000-8000-000000000002 --yes",
    "config show",
    "config list",
    "config create FOLDER/document --note fixture",
    "config activate 2",
    "computers list",
    "computers waiting",
    "computers installer windows FOLDER/setup.exe --replace",
    "computers accept 012345 --same Mac",
    "computers decline 012345",
    "computers code --label Mac --minutes 5",
    "computers edit Mac --rename Desk",
    "computers pause Mac",
    "computers resume Mac",
    "computers update Mac",
    "computers revoke Mac --yes",
    "computers revoke Mac --sets-end --yes",
    "app-settings list",
    "app-settings set theme dark",
    "app-settings set auto-minimize 3 --computer Mac",
    "app-settings history theme --computer Mac",
    "app-settings revert theme 1 --computer Mac",
    "app-settings copy Mac PC",
    "password set --new-password-file FOLDER/password",
    "storage show",
    "storage register --location nas --uuid 00000000-0000-4000-8000-000000000003",
    "database show",
    "database check --host db.invalid",
    "database save --host db.invalid --yes",
    "database initialize --host db.invalid --migration-password-file FOLDER/password --yes",
    "database verify",
    "photos --pages 3",
    "gallery list --view without-caption --folder Fixture --search blue --pages 2",
    "gallery list --view without-caption --reason no_person --pages 2",
    "gallery missing",
    "gallery counts",
    "gallery folders",
    "gallery show 8",
    "gallery save 8 FOLDER/photo.jpg --replace",
    "gallery save 8 FOLDER/small.jpg --size 400 --replace",
    "gallery caption set 8 wall",
    "gallery caption length wall",
    "gallery caption choose 8 2",
    "gallery caption rewrite 8",
    "gallery caption cancel 8",
    "duplicates same",
    "duplicates plan",
    "duplicates similar --pages 2 --limit 1",
    "duplicates keep-one 8 4 --yes",
    "duplicates keep-all 8",
    "duplicates dismiss 8 9",
    "trash list",
    "trash put 8 --place 5 --yes",
    "trash restore 5 6",
    "trash delete 5 --yes",
    "speed",
    "speed slow",
    "speed --count-anew --day-limit --yes",
    "speed normal --lift-slowdown --yes",
    "dev-mode",
    "dev-mode on --yes",
    "dev-mode off",
    "rota",
    "rota on",
    "rota off",
    "hours",
    "hours --windows 10-13,17:30-22 --keep",
    "hours --off --free-until 2026-01-31T13:00",
    "hours --begin-now Mac",
    "photo-choice",
    "photo-choice any_trace --from 0.3",
    "archive status",
    "archive check --wait --timeout 1",
    "archive check --preview",
    "archive check --full",
    "archive answer keep",
    "archive answer removed --yes",
    "archive schedule --on --every 6 --full-at 03:30",
    "audit",
    "phones list",
    "phones try 아이폰",
    "phones remove 아이폰 --yes",
    "maintenance show",
    "maintenance stop --wait --timeout 1",
    "maintenance start",
    "update show",
    "update agree --yes",
    "logs",
];

#[tokio::test]
async fn every_command_works_and_together_they_use_every_route() {
    let seen = Shared::default();
    let terminal = Terminal::new(Arc::clone(&seen)).await;
    for command in muselens_cli::commands() {
        let Some(command) = command.strip_prefix("server ") else {
            continue;
        };
        let tried = |known: &&str| *known == command || known.starts_with(&format!("{command} "));
        assert!(COMMANDS.iter().any(tried), "try {command} here");
    }
    for command in COMMANDS {
        for json in [false, true] {
            let (exit, text) = terminal.run(json, command).await;
            assert_eq!(exit, Exit::Ok, "{command}: {text}");
            assert!(!text.is_empty(), "{command}");
            assert!(!text.contains("fixture-password"), "{command}");
            if json {
                for line in text.lines() {
                    assert!(
                        serde_json::from_str::<Value>(line).is_ok_and(|told| told.is_object()),
                        "{command}: {line}"
                    );
                }
            }
        }
    }
    let used = seen.lock().unwrap().routes.clone();
    let known: BTreeSet<_> = ROUTES
        .iter()
        .map(|route| (route.method.to_owned(), route.path.to_owned()))
        .collect();
    assert_eq!(used, known);
}

#[tokio::test]
async fn nothing_is_taken_away_without_a_yes() {
    let seen = Shared::default();
    let terminal = Terminal::new(Arc::clone(&seen)).await;
    for command in COMMANDS
        .iter()
        .filter(|command| command.ends_with(" --yes"))
    {
        let (exit, text) = terminal.run(true, command.trim_end_matches(" --yes")).await;
        assert_eq!(exit, Exit::Owner, "{command}: {text}");
        let told: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(told["error"]["code"], "confirmation_needed");
    }
    // Plans and checks were asked for, and nothing else.
    for (path, body) in &seen.lock().unwrap().changes {
        assert!(
            path.ends_with("/plan")
                || (path == "/storage/database" && body.contains("action=check")),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_change_keeps_what_it_does_not_name() {
    let seen = Shared::default();
    let terminal = Terminal::new(Arc::clone(&seen)).await;
    terminal
        .run(false, "profiles settings fixture --weight 5")
        .await;
    let seen = seen.lock().unwrap();
    let (path, body) = &seen.changes[0];
    assert_eq!(path, "/web/v1/profiles/7/settings");
    let mut body: Value = serde_json::from_str(body).unwrap();
    let request = body.as_object_mut().unwrap().remove("request_id");
    assert!(request.is_some());
    assert_eq!(
        body,
        json!({"username":"fixture","folder":"Fixture","enabled":true,"display_order":4,
            "selection_weight":5,"row_version":3,"overrides":{"a":1}})
    );
}

#[tokio::test]
async fn waiting_jobs_end_only_as_they_were_shown() {
    let seen = Shared::default();
    let terminal = Terminal::new(Arc::clone(&seen)).await;
    terminal
        .run(false, &format!("jobs cancel {JOB} --yes"))
        .await;
    let (path, body) = seen.lock().unwrap().changes.pop().unwrap();
    assert_eq!(path, "/web/v1/jobs/cancel");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        body["jobs"],
        json!([{"job_id":JOB,"state":"paused","latest_run_id":null,"configuration_revision_id":4}])
    );
}

#[tokio::test]
async fn a_caption_is_changed_from_the_one_that_counts_now() {
    let seen = Shared::default();
    let terminal = Terminal::new(Arc::clone(&seen)).await;
    for (command, path, wanted) in [
        ("set 8 wall", "", json!({"shown":3,"text":"wall"})),
        ("choose 8 2", "/current", json!({"shown":3,"caption":2})),
        ("rewrite 8", "/job", json!({})),
        ("cancel 8", "/job/cancel", json!({})),
    ] {
        terminal
            .run(false, &format!("gallery caption {command}"))
            .await;
        let (asked, body) = seen.lock().unwrap().changes.pop().unwrap();
        assert_eq!(asked, format!("/web/v1/photos/8/caption{path}"));
        let mut body: Value = serde_json::from_str(&body).unwrap();
        let request = body.as_object_mut().unwrap().remove("request_id");
        assert!(request.is_some_and(|id| id.as_str().is_some_and(|id| id.len() == 36)));
        assert_eq!(body, wanted);
    }
}

#[tokio::test]
async fn records_that_break_a_promise_are_named_and_the_command_fails() {
    let seen = Shared::default();
    let terminal = Terminal::new(Arc::clone(&seen)).await;
    seen.lock().unwrap().broken = 2;
    for (json, wanted) in [(false, "post 0, post 1"), (true, "records_broken")] {
        let (exit, told) = terminal.run(json, "database verify").await;
        assert_eq!(exit, Exit::Refused, "{told}");
        assert!(told.contains("finished_posts") || !json, "{told}");
        assert!(told.contains(wanted), "{told}");
    }
}

#[tokio::test]
async fn why_no_caption_came_is_told_in_words() {
    let terminal = Terminal::new(Shared::default()).await;
    let (_, told) = terminal.run(false, "gallery show 8").await;
    let why = "unwritten.reason: 글이 너무 짧습니다";
    assert!(told.contains(why), "{told}");
    // A program reads the name.
    let (_, told) = terminal.run(true, "gallery show 8").await;
    assert!(told.contains("format_short"), "{told}");
}

#[tokio::test]
async fn files_go_to_the_trash_as_they_were_chosen() {
    let seen = Shared::default();
    let terminal = Terminal::new(Arc::clone(&seen)).await;
    for (command, path, wanted) in [
        (
            "duplicates keep-one 8 4 --yes",
            "duplicates/same/keep-one",
            json!({"photo":8,"keep":4,"trash":[5]}),
        ),
        (
            "duplicates keep-all 8",
            "duplicates/same/keep-all",
            json!({"photo":8,"places":[4,5]}),
        ),
        (
            "trash put 8 --place 5 --yes",
            "trash",
            json!({"photo":8,"place":5,"last":false}),
        ),
        ("trash restore 5", "trash/restore", json!({"place":5})),
        (
            "trash delete 5 5 --yes",
            "trash/delete",
            json!({"places":[5],"files":1,"bytes":5}),
        ),
        (
            "archive check",
            "archive-check/run",
            json!({"kind":"quick"}),
        ),
        (
            "archive check --full",
            "archive-check/run",
            json!({"kind":"full"}),
        ),
        (
            "archive check --preview",
            "archive-check/run",
            json!({"kind":"preview"}),
        ),
        (
            "archive answer removed --yes",
            "archive-check/answer",
            json!({"until":"2026-01-02T03:04:05Z","yes":true}),
        ),
        (
            "archive schedule --on --full-at 04:05",
            "archive-check/schedule",
            json!({"schedule":{"on":true,"every_hours":1,"full_at":245}}),
        ),
    ] {
        terminal.run(false, command).await;
        let (asked, body) = seen.lock().unwrap().changes.pop().unwrap();
        assert_eq!(asked, format!("/web/v1/{path}"));
        let mut body: Value = serde_json::from_str(&body).unwrap();
        body.as_object_mut().unwrap().remove("request_id");
        assert_eq!(body, wanted);
    }
    for (command, exit) in [
        ("duplicates keep-one 8 9 --yes", Exit::Refused),
        ("trash put 8 --yes", Exit::Usage),
        ("trash delete 5", Exit::Owner),
        ("trash delete 5 6 --yes", Exit::Refused),
        ("trash delete --yes", Exit::Usage),
        ("trash put 8 --place 9 --yes", Exit::Refused),
        ("duplicates dismiss 8", Exit::Usage),
        ("archive answer removed", Exit::Owner),
        ("archive schedule --full-at 24:00", Exit::Usage),
        ("archive schedule --on --off", Exit::Usage),
        ("archive check --full --preview", Exit::Usage),
    ] {
        assert_eq!(terminal.run(true, command).await.0, exit, "{command}");
    }
    assert!(seen.lock().unwrap().changes.is_empty());
}

#[tokio::test]
async fn a_saved_photo_replaces_no_other_file_unasked() {
    let terminal = Terminal::new(Shared::default()).await;
    let read = || std::fs::read(terminal.file("photo.jpg")).unwrap();
    std::fs::write(terminal.file("photo.jpg"), "mine").unwrap();
    let save = "gallery save 8 FOLDER/photo.jpg";
    let (exit, text) = terminal.run(true, save).await;
    assert!(exit == Exit::Usage && text.contains("--replace"), "{text}");
    assert_eq!(read(), b"mine");
    let (exit, _) = terminal.run(true, &format!("{save} --replace")).await;
    assert_eq!((exit, read()), (Exit::Ok, b"picture".to_vec()));
}

#[tokio::test]
async fn settings_of_the_apps_are_sent_for_the_place_they_are_meant_for() {
    let seen = Shared::default();
    let terminal = Terminal::new(Arc::clone(&seen)).await;
    for (command, computer, settings) in [
        ("set theme dark", None, json!({"theme":"dark"})),
        ("set theme default", None, json!({"theme":null})),
        ("set notify off", None, json!({"notify":false})),
        // The name of a computer that was replaced means the new one.
        (
            "set auto-minimize 3 --computer Mac",
            Some(ID),
            json!({"auto_minimize":3}),
        ),
        (
            "revert theme 1 --computer PC",
            Some(RUNNING),
            json!({"theme":"dark"}),
        ),
        ("revert theme 2", None, json!({"theme":null})),
    ] {
        let (exit, text) = terminal.run(true, &format!("app-settings {command}")).await;
        assert_eq!(exit, Exit::Ok, "{text}");
        let body = seen.lock().unwrap().changes.pop().unwrap().1;
        let mut body: Value = serde_json::from_str(&body).unwrap();
        body["request_id"].take();
        let mut wanted = json!({"request_id":null,"settings":settings});
        if let Some(id) = computer {
            wanted["computer"] = id.into();
        }
        assert_eq!(body, wanted, "{command}");
    }
    let captions = json!({"computers":[{"name":"","address":"http://10.0.0.2:11434","model":"demo"}],
        "mode":"auto","order":[],"limit":20});
    let command = format!("app-settings set caption-computers {captions}");
    let (exit, text) = terminal.run(true, &command).await;
    assert_eq!(exit, Exit::Ok, "{text}");
    let body = seen.lock().unwrap().changes.pop().unwrap().1;
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["settings"]["caption_computers"], captions);
    // The old one is copied by its number, and only what it had of its own.
    terminal
        .run(true, &format!("app-settings copy {JOB} PC"))
        .await;
    let body = seen.lock().unwrap().changes.pop().unwrap().1;
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        (&body["computer"], &body["settings"]["theme"]),
        (&json!(RUNNING), &json!("light"))
    );
    assert_eq!(
        body["settings"].as_object().unwrap().get("ticker"),
        Some(&Value::Null)
    );
    for (command, code) in [
        ("set colour dark", "unknown_setting"),
        ("set theme blue", "unknown_value"),
        ("set notify yes", "unknown_value"),
        ("set auto-minimize 2", "unknown_value"),
        ("set caption-computers off", "unknown_value"),
        ("set caption-computers {}", "unknown_value"),
        ("set theme dark --computer Linux", "unknown_computer"),
        ("revert theme 9", "unknown_change"),
    ] {
        let (exit, text) = terminal.run(true, &format!("app-settings {command}")).await;
        assert!(exit == Exit::Refused && text.contains(code), "{text}");
    }
    assert!(seen.lock().unwrap().changes.is_empty());
    let (_, shown) = terminal.run(false, "app-settings list").await;
    assert!(
        shown.contains("이 컴퓨터") && shown.contains("Mac (연결 끊김)"),
        "{shown}"
    );
    let (_, shown) = terminal.run(false, "app-settings history theme").await;
    assert!(
        shown.contains("default") && shown.contains("Mac"),
        "{shown}"
    );
}

#[tokio::test]
async fn refusals_and_absence_have_their_own_ends() {
    let mut terminal = Terminal::new(Shared::default()).await;
    let end = async |terminal: &Terminal, command| {
        let (exit, text) = terminal.run(true, command).await;
        let code = serde_json::from_str::<Value>(text.trim()).unwrap_or_default();
        (
            exit,
            code["error"]["code"].as_str().unwrap_or("").to_owned(),
        )
    };
    let blocked = "jobs cancel 00000000-0000-4000-8000-000000000003 --yes";
    let refused = |code: &str| (Exit::Refused, code.to_owned());
    assert_eq!(
        end(&terminal, "profiles pause nobody").await,
        refused("unknown_profile")
    );
    assert_eq!(end(&terminal, blocked).await, refused("jobs_blocked"));
    assert_eq!(end(&terminal, "profiles").await.0, Exit::Usage);
    assert_eq!(
        end(&terminal, "profiles pause").await,
        (Exit::Usage, "usage".into())
    );
    // A server that is ended after it took the request, and in the middle of its answer.
    for left in ["", "HTTP/1.1 200 OK\r\ncontent-length: 90\r\n\r\n{\"stat"] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        terminal.address = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut asked = [0; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut asked).await;
            let _ = tokio::io::AsyncWriteExt::write_all(&mut stream, left.as_bytes()).await;
        });
        assert_eq!(
            end(&terminal, "health").await,
            (Exit::Away, "cut_off".into())
        );
        server.await.unwrap();
    }
    terminal.address = "http://127.0.0.1:1".into();
    assert_eq!(
        end(&terminal, "health").await,
        (Exit::Away, "not_reachable".into())
    );
    // The report still tells what the records hold.
    let (exit, told) = terminal.run(true, "report").await;
    let told: Value = serde_json::from_str(told.trim()).unwrap();
    assert_eq!(exit, Exit::Away);
    assert_eq!(
        told["error"]["facts"]["checks"].as_array().unwrap().len(),
        2
    );
    let (exit, told) = terminal.run(false, "report").await;
    assert_eq!(exit, Exit::Away);
    assert!(
        told.contains("[확인 필요] 서버") && told.contains("최근 오류"),
        "{told}"
    );
}

#[tokio::test]
async fn skipped_posts_are_told_with_what_becomes_of_them() {
    let seen = Shared::default();
    let terminal = Terminal::new(seen.clone()).await;
    let (_, shown) = terminal.run(false, "profiles skipped @Fixture").await;
    // Both pages.
    assert_eq!(shown.matches("Abc_1").count(), 2, "{shown}");
    assert!(shown.contains("사진을 내려받지 못했습니다") && shown.contains("다음 수집 때"));
}

#[tokio::test]
async fn commands_are_written_down_without_what_was_typed() {
    let terminal = Terminal::new(Shared::default()).await;
    terminal.run(false, "profiles pause fixture").await;
    terminal.run(false, "computers code --label Mac").await;
    let folder = terminal.file("logs");
    let text = std::fs::read_to_string(Path::new(&folder).join("cli.jsonl")).unwrap();
    assert!(text.contains("\"command\":\"server profiles pause\""));
    for private in ["fixture", "Mac", "one-time", "token"] {
        assert!(!text.contains(private), "{private}");
    }
    let (_, shown) = terminal.run(false, "logs --search enroll --last 5").await;
    assert_eq!(shown.trim(), "기록이 없습니다.");
    let (_, shown) = terminal.run(true, "logs --last 1 --source cli").await;
    let line: Value = serde_json::from_str(shown.trim()).unwrap();
    assert_eq!(line["fields"]["command"], "server computers code");
}
