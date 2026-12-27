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
use scrapper_cli::{Exit, Out, ROUTES};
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
        ("GET", "/") => ok(json!({"stats":{"active_jobs":2}})),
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
        (_, path) if path.starts_with("/web/v1/profiles") => ok(profile()),
        ("GET", "/profiles") => ok(json!({"profiles":[{"id":7,"username":"fixture",
            "folder":"Fixture","enabled":true,"display_order":4,"selection_weight":2,
            "overrides":{"a":1},"row_version":3}]})),
        ("POST", "/profiles/delete/confirm" | "/profiles/delete") => {
            ok(json!({"can_delete":true,"profiles":[{"username":"fixture"}]}))
        }
        ("GET", "/jobs") if query.contains("older=") => ok(json!({"jobs":[
            {"id":RUNNING,"state":"running","can_cancel":true}]})),
        ("GET", "/jobs") => ok(json!({"older_url":"/jobs?older=1.x","jobs":[
            {"id":JOB,"state":"paused","can_cancel":true,"pinned_username":"fixture"},
            {"id":ID,"state":"queued","can_cancel":true,"queue_cancel_blocker":"awaiting_upload"}]})),
        ("POST", "/jobs/queue-cancel/confirm") => {
            ok(json!({"selection_json":"[selection]","review_proof":"proof"}))
        }
        ("POST", "/jobs/queue-cancel") => ok(json!({"cancelled":1,"blocked":false})),
        ("GET", "/configuration") => ok(json!({"document":"{\"a\":1}","revisions":[
            {"id":31,"revision_no":2,"active":true,"document":{"a":1}}]})),
        ("GET", "/clients") => ok(json!({"agents":[{"id":ID,"name":"Mac","enabled":true}]})),
        ("POST", "/clients/enrollment") => ok(json!({"code":"one-time"})),
        ("GET", "/storage") => ok(json!({"archives":[],"locations":[],"diagnostics":null})),
        ("GET" | "POST", "/storage/database") => {
            assert_eq!(headers["host"], "outside.invalid");
            assert_eq!(headers["origin"], "https://outside.invalid");
            set(
                "scrapper_database_csrf=setup; Path=/storage/database",
                ok(
                    json!({"csrf":"setup","result":if query.is_empty() {"empty"} else {query},
                    "review_proof":"proof","message":"fixture"}),
                ),
            )
        }
        ("GET", "/photos") if query.is_empty() => ok(
            json!({"page":{"photos":[{"file_id":9,"filename":"a.jpg","sources":[]}],"before":9}}),
        ),
        ("GET", "/photos") => ok(json!({"page":{"photos":[],"before":null}})),
        ("GET", "/audit") => ok(json!({"events":[{"action":"profile.created"}]})),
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
        let exit = scrapper_cli::run(arguments.into_iter().map(Into::into), out).await;
        let text = String::from_utf8(page.0.lock().unwrap().clone()).unwrap();
        (exit, text)
    }
}

/// One way to use each command. A command that is missing here fails the test below.
const COMMANDS: &[&str] = &[
    "health",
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
    "computers code --label Mac --minutes 5",
    "computers revoke Mac --yes",
    "storage show",
    "storage register --location nas --uuid 00000000-0000-4000-8000-000000000003",
    "database show",
    "database check --host db.invalid",
    "database save --host db.invalid --yes",
    "database initialize --host db.invalid --migration-password-file FOLDER/password --yes",
    "photos --pages 3",
    "audit",
    "update show",
    "update agree --yes",
    "logs",
];

#[tokio::test]
async fn every_command_works_and_together_they_use_every_route() {
    let seen = Shared::default();
    let terminal = Terminal::new(Arc::clone(&seen)).await;
    for command in scrapper_cli::commands() {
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
                        serde_json::from_str::<Value>(line).is_ok(),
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
            path.ends_with("/confirm")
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
    assert_eq!(path, "/profiles/7/settings");
    for field in [
        "username=fixture",
        "folder=Fixture",
        "enabled=true",
        "display_order=4",
        "selection_weight=5",
        "row_version=3",
        "overrides_json=%7B%22a%22%3A1%7D",
    ] {
        assert!(body.contains(field), "{field} in {body}");
    }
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
    terminal.address = "http://127.0.0.1:1".into();
    assert_eq!(
        end(&terminal, "health").await,
        (Exit::Away, "not_reachable".into())
    );
}

#[tokio::test]
async fn skipped_posts_are_told_with_what_becomes_of_them() {
    let seen = Shared::default();
    let terminal = Terminal::new(seen.clone()).await;
    let (_, shown) = terminal.run(false, "profiles skipped @Fixture").await;
    // Both pages.
    assert_eq!(shown.matches("Abc_1").count(), 2, "{shown}");
    assert!(shown.contains("내려받기 실패") && shown.contains("다음 수집부터"));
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
    let (_, shown) = terminal.run(false, "logs --text enroll --last 5").await;
    assert_eq!(shown.trim(), "기록이 없습니다.");
    let (_, shown) = terminal.run(true, "logs --last 1 --source cli").await;
    let line: Value = serde_json::from_str(shown.trim()).unwrap();
    assert_eq!(line["fields"]["command"], "server computers code");
}
