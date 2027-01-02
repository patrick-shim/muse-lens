//! Every command of `muselens app` against a stand-in for the running app that keeps count of
//! what it was asked for.
#![cfg(unix)]
mod common;

use common::Page;
use muselens_cli::{Exit, Out};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};

/// Words of each command. `CODE` stands for a file with a connection code.
const COMMANDS: &[&str] = &[
    "start",
    "report",
    "report --show",
    "open",
    "open collect",
    "open captions",
    "open profiles",
    "open health",
    "open history",
    "open settings",
    "status",
    "wait --timeout 5",
    "choose @Fixture",
    "choose --all",
    "collect fixture --switch",
    "collect fixture other",
    "collect fixture other --switch",
    "collect other fixture --rest",
    "collect",
    "collect fixture --wait --timeout 5",
    "collect --all",
    "pause",
    "stop",
    "resume",
    "resume --wait",
    "retry",
    "cancel-wait",
    "instagram",
    "instagram --done",
    "connect nas.home:8081",
    "connect nas.home:8081 --name computer",
    "connect --code-file CODE --name computer",
    "connect --stop",
    "check",
    "disconnect --yes",
    "computer-name",
    "computer-name desk",
    "switch-account --yes",
    "profiles list --search fix",
    "profiles add new --folder New",
    "profiles edit fixture --folder Other",
    "profiles pause fixture",
    "profiles resume fixture",
    "profiles archive fixture",
    "profiles restore fixture",
    "profiles priority fixture high",
    "profiles skipped fixture",
    "profiles retry fixture",
    "profiles retry fixture --post Abc_1 --slide 3",
    "captions show",
    "captions setup",
    "captions setup --model model",
    "captions save 1 --address http://computer:11434 --model model",
    "captions remove 1",
    "captions accept http://10.0.0.2:11434",
    "captions decline http://10.0.0.2:11434",
    "captions limit 20",
    "captions limit --none",
    "captions choice auto",
    "captions choice chosen --order 1,0",
    "captions name 1 desk",
    "captions name 1",
    "captions check",
    "captions refresh",
    "captions retry",
    "captions retry 386113 7",
    "photo-choice",
    "photo-choice person",
    "photo-choice any_trace --from 0.2",
    "speed",
    "speed fast",
    "speed --day-limit",
    "speed --count-anew --yes",
    "speed --no-day-limit-until 2026-01-31T13:00",
    "hours",
    "hours --windows 10-13,17:30-22 --free-until 2026-01-31T13:00",
    "hours --off",
    "hours --once",
    "hours --keep",
    "hours --begin-now",
    "schedule",
    "schedule fixture --every month --take",
    "schedule fixture --set 2 --every week",
    "schedule --set 3 --none",
    "schedule --none",
    "schedule --from Old --set 2",
    "schedule --from Old --set 1 --drop",
    "schedule fixture --set 2 --of Old",
    "schedule --none --set 2 --of Old",
    "photo-trial start",
    "photo-trial start --count 20 --wait --timeout 5",
    "photo-trial show",
    "photo-trial show --from 0.2",
    "photo-trial stop",
    "dropped",
    "dropped --profile fixture",
    "faces",
    "auto-resume",
    "auto-resume on",
    "notify off",
    "ticker off",
    "start-minimized off",
    "detailed-tracing on",
    "log-sending",
    "log-sending on --level debug --keep-mb 50",
    "auto-minimize",
    "theme",
    "language",
    "language en",
    "auto-minimize off",
    "auto-minimize 3",
    "computers",
    "computers pause b",
    "computers resume b",
    "computers update b",
    "health",
    "window",
    "window open",
    "window minimize",
    "machine",
    "update show",
    "update look",
    "update install",
    "theme dark",
    "gallery",
    "server-screen",
    "server-screen settings",
    "dismiss",
    "files-seen",
    "folder",
    "logs",
    "quit",
];

type Seen = Arc<Mutex<Vec<Value>>>;

struct App {
    folder: tempfile::TempDir,
    seen: Seen,
}

fn view(state: &str) -> Value {
    json!({"version":"0.0.0","run":{"state":state,"postsDone":3,"postsTotal":9,"profile":"fixture","until":1_700_000_000_000_i64,"lists":{"postsFrom":1_700_000_000_000_i64},
            "refusal":{"at":1_700_000_000_000_i64,"source":"page","said":"Please wait"}},
            "schedule":{"most":5,"now":"2026-01-31T04:00:00Z","busy":false,"others":[{"set":2,"computer":"old","name":"Old","removed":false,"silent":true,"away":true,"every":"week","profiles":[],"due_at":"2026-01-30T15:00:00Z","due":false,"late":false}],"sets":3,"own":{"set":1,"computer":"x","name":"Mac","removed":false,
                "every":"two_weeks","profiles":[{"id":7,"username":"fixture","left":true}],"due_at":"2026-01-30T15:00:00Z","due":true,"late":false}},
            "speed":{"speed":"normal","busy":false,"lowered":{"posts_a_day":125,"refused":true},"posts_from":"2026-01-31T04:00:00Z","hours":{"on":true,"windows":[{"from":600,"to":780}],"opens_at":"2026-01-31T04:00:00Z"},"used":[{"last_hour":{"posts":1,"lists":2},
                "last_24_hours":{"posts":3,"lists":4},"busiest_hour":{"posts":5,"lists":6}}],
                "offers":[{"speed":"normal","minutes_for_100_posts":60,"posts_a_day":500}]},
        "logs":{"on":true,"state":"sent","level":"info","keep_mb":20,"waiting_bytes":0,"lost":0},
        "settings":{"autoResume":true,"autoMinimize":3,"theme":"dark","language":"ko"},
        "trial":{"state":"ended"},"choice":{"choice":"any_trace","judged":{"all":3,"any_trace":2,"person":1}},
        "engine":{"connection":"connected","selected":"fixture",
            "joining":{"needed":false,"busy":state=="working","computer":"desk","server":"http://nas.home:8081","digits":"012345","moved":state=="moved"},
            "captions":{"use":{"state":"writing","tone":"ok","text":"fixture writes","computer":"Fixture PC","model":"fixture:8b","why":"Mac: off"},"computers":[{"slot":1,"address":"http://c:1","model":"m","status":"s"}],"limit":null,
                "given_up":[{"id":386113,"reason":"글이 너무 깁니다","text":"Too long","at":5}],"given_up_total":1},
            "captionOffers":[{"name":"","address":"http://10.0.0.2:11434","model":"m","changed":false}]},
        "health":{"at":1_700_000_000_000_i64,"parts":[{"part":"database","tone":"ok","text":"fine"}],
            "problems":[{"kind":"backup_overdue","username":null,"count":1,"at":null}]},
        "history":[{"at":1_700_000_000_000_i64,"tone":"ok","text":"event"}]})
}

async fn answer(request: Value, state: &str, stream: &mut (impl AsyncWriteExt + Unpin)) {
    let mut say = async |answer: Value| {
        let _ = stream.write_all(format!("{answer}\n").as_bytes()).await;
    };
    match request["ask"].as_str().unwrap() {
        // It is ended before it answers, or in the middle of its answer.
        "command" if state == "killed" => {}
        "view" if state == "killed" => {
            let _ = stream.write_all(br#"{"ok":true,"view":{"ru"#).await;
        }
        "view" if state == "secrets" => {
            let mut view = view("waiting");
            view["unread"] =
                json!([{"name": "settings_before", "at": 1, "aside": "settings.json.broken"}]);
            view["mismatch"] = json!("server_behind");
            view["run"]["step"] = json!("https://cdn.invalid/a.jpg?oh=hiddensignature");
            view["engine"]["recent"] =
                json!([{"at": 1, "tone": "bad", "text": "password: hidden-word"}]);
            view["engine"]["captions"]["now"] =
                json!({"src": "data:image/jpeg;base64,aGlkZGVucGljdHVyZQ"});
            say(json!({"ok":true,"view":view})).await;
        }
        "view" if state.starts_with("captions_") => {
            let mut view = view("idle");
            view["engine"]["captions"] = Value::Null;
            if state == "captions_found" {
                view["engine"]["captionSetup"] = json!({"state":"ready","models":["fixture:8b"]});
            }
            say(json!({"ok":true,"view":view})).await;
        }
        "view" if state == "turn" => {
            let mut view = view("working");
            view["run"]["step"] = json!("open");
            view["run"]["pause"] =
                json!({"situation":"pace","turn":true,"from":1,"until":4_000_000_000_000_i64});
            say(json!({"ok":true,"view":view})).await;
        }
        "view" => say(json!({"ok":true,"view":view(state)})).await,
        "watch" => {
            say(json!({"ok":true,"view":view("working")})).await;
            say(json!({"ok":true,"view":view(state)})).await;
        }
        "window" => {
            say(json!({"ok":true,"window":{"open":true,"seconds_left":42}})).await;
        }
        "machine" => {
            say(
                json!({"ok":true,"reading":{"cpu":0.25,"memory":{"used":3,"total":9},
                "network":{"received":1500,"sent":0}}}),
            )
            .await;
        }
        "computers" => {
            let own = json!({"id":"a","name":"Fixture Mac","own":true,"state":"idle","words":"받는 일이 없습니다","seen":1_700_000_000_000_i64});
            let other = json!({"id":"b","name":"Fixture PC","own":false,"state":"working","words":"받는 중",
                "profile":"fixture","folder":"Fixture","done":3,"total":350,
                "ordered":{"order":"pause","state":if state == "cut" {"refused"} else {"done"},"words":"없는 일입니다."}});
            say(json!({"ok":true,"computers":[own, other]})).await;
        }
        "faces" => {
            let face = |profile: &str, from: Option<&str>| json!({"profile":profile,"folder":"Fixture","from":from});
            say(json!({"ok":true,"told":state != "old","faces":[
                face("fixture", Some("server")), face("other", Some("computer")), face("third", None)]}))
            .await;
        }
        "dropped" => {
            let photo = |profile: &str, score: f64| {
                json!({"profile":profile,"post":"Abc_1","slide":2,
                "score":score,"asked":score>0.2,"at":"2026-12-27T14:00:00.000Z","file":format!("/pictures/{profile}.jpg")})
            };
            say(json!({"ok":true,"photos":[photo("fixture", 0.223), photo("other", 0.1)]})).await;
        }
        "trial" => {
            let mut trial = json!({"state":"ended","all":3,"judged":2,"skipped":1});
            if state == "cut" {
                trial["why"] = json!("storage_away");
            }
            say(json!({"ok":true,"trial":trial,
                "line":{"now":0.291,"person":0.4},
                "counts":{"all":3,"now":1,"next":2,"added":1,"dropped":0},
                "photos":[{"photo":7,"score":0.9}]}))
            .await;
        }
        "profiles" => {
            let request = &request["request"];
            let profile = json!({"id":7,"username":"fixture","folder":"Fixture","state":"on",
                "priority":"normal","version":3});
            let body = if request["path"] == "/7/skipped" {
                json!({"posts":[{"post":"Abc_1","reason":"download_failed","missing_photos":0,
                    "tries":1,"next":"next_run"}],"total":1})
            } else if request["method"] == "GET" {
                json!({"profiles":[profile],"next_cursor":null})
            } else {
                let body = &request["body"];
                assert!(body["request_id"].is_string());
                if body["posts"] == json!(["Abc_1"]) {
                    assert_eq!(body["slide"], 3);
                }
                profile
            };
            say(json!({"ok":true,"answer":{"status":200,"body":body}})).await;
        }
        _ if request["command"]["theme"] == "light" => {
            say(json!({"ok":false,"code":"nothing_to_do","message":"words of the app"})).await;
        }
        _ => say(json!({"ok":true})).await,
    }
}

impl App {
    /// `state` is what a collection has come to when somebody asks.
    fn new(state: &'static str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let control = folder.path().join("Operations/Control");
        std::fs::create_dir_all(&control).unwrap();
        let address = control.join("app.sock");
        let known = json!({"address": address, "token": "fixture-token"});
        std::fs::write(control.join("control.json"), known.to_string()).unwrap();
        let logs = folder.path().join("Operations/logs");
        let fields = json!({"code": "app_started"});
        muselens_logs::append(&logs, "app", "INFO", fields).unwrap();
        std::fs::write(folder.path().join("code"), "fixture-code\n").unwrap();
        let seen = Seen::default();
        let listener = UnixListener::bind(address).unwrap();
        let kept = Arc::clone(&seen);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let seen = Arc::clone(&kept);
                tokio::spawn(async move { Self::serve(stream, seen, state).await });
            }
        });
        Self { folder, seen }
    }
    async fn serve(stream: UnixStream, seen: Seen, state: &str) {
        let (reader, mut writer) = stream.into_split();
        let line = BufReader::new(reader).lines().next_line().await;
        let mut request: Value = serde_json::from_str(&line.unwrap().unwrap()).unwrap();
        assert_eq!(request["token"].take(), "fixture-token");
        seen.lock().unwrap().push(request.clone());
        let looked = seen
            .lock()
            .unwrap()
            .iter()
            .any(|one| one["command"]["type"] == "caption-refresh");
        let state = if looked && state == "captions_unknown" {
            "captions_found"
        } else {
            state
        };
        answer(request, state, &mut writer).await;
    }
    async fn run(&self, json: bool, words: &str) -> (Exit, String) {
        run(self.folder.path(), json, words).await
    }
    fn commands(&self) -> Vec<Value> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .filter(|request| request["ask"] == "command")
            .map(|request| request["command"].clone())
            .collect()
    }
}

async fn run(folder: &Path, json: bool, words: &str) -> (Exit, String) {
    let page = Page::default();
    let mut arguments = vec!["muselens".into(), "app".into(), "--data".into()];
    arguments.push(folder.to_str().unwrap().to_owned());
    arguments.extend(json.then(|| "--json".into()));
    let code = folder.join("code");
    arguments.extend(
        words
            .split(' ')
            .map(|word| word.replace("CODE", code.to_str().unwrap())),
    );
    let exit = muselens_cli::run(
        arguments.into_iter().map(Into::into),
        Out::to(Box::new(page.clone())),
    )
    .await;
    let text = page.0.lock().unwrap().clone();
    (exit, String::from_utf8(text).unwrap())
}

/// Nobody opened the page for captions yet, which is where the app begins to look.
#[tokio::test]
async fn the_captions_of_a_new_app_are_looked_for_when_somebody_asks() {
    let app = App::new("captions_unknown");
    let (exit, text) = app.run(false, "captions show").await;
    assert_eq!(exit, Exit::Ok, "{text}");
    assert!(text.contains("captions setup") && text.contains("fixture:8b"));
    let (exit, _) = app.run(false, "captions show").await;
    assert_eq!(exit, Exit::Ok);
    assert_eq!(app.commands(), [json!({"type": "caption-refresh"})]);
}

#[tokio::test]
async fn every_command_works_and_the_list_for_the_app_is_right() {
    let app = App::new("done");
    for command in muselens_cli::commands() {
        let Some(command) = command.strip_prefix("app ") else {
            continue;
        };
        let tried = |known: &&str| *known == command || known.starts_with(&format!("{command} "));
        assert!(COMMANDS.iter().any(tried), "try {command} here");
    }
    for command in COMMANDS {
        for json in [false, true] {
            let (exit, text) = app.run(json, command).await;
            assert_eq!(exit, Exit::Ok, "{command}: {text}");
            assert!(!text.is_empty(), "{command}");
            for line in text.lines().filter(|_| json) {
                assert!(
                    serde_json::from_str::<Value>(line).is_ok_and(|told| told.is_object()),
                    "{command}: {line}"
                );
            }
        }
    }
    let seen = app.seen.lock().unwrap().clone();
    let sent: BTreeSet<String> = seen
        .iter()
        .filter_map(|request| {
            let command = request["command"]["type"].as_str();
            let screen = request["screen"].as_str();
            command
                .map(|name| format!("command {name}"))
                .or(screen.map(|name| format!("screen {name}")))
        })
        .collect();
    let listed: BTreeSet<String> = include_str!("../app-commands.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(str::to_owned)
        .collect();
    assert_eq!(sent, listed);
}

#[tokio::test]
async fn every_computer_is_told_with_its_work() {
    let (_, text) = App::new("done").run(false, "computers").await;
    let [_, own, other] = text.lines().collect::<Vec<_>>()[..] else {
        panic!("{text}")
    };
    assert!(own.contains("Fixture Mac (이 컴퓨터)") && own.contains("받는 일이 없습니다"));
    assert!(other.contains("fixture (Fixture)") && other.contains("3 / 350개"));
}

#[tokio::test]
async fn another_computer_is_asked_by_its_name_and_its_answer_is_told() {
    let app = App::new("done");
    let (_, text) = app.run(false, "computers pause b").await;
    assert!(
        text.contains("Fixture PC의 수집을 일시정지했습니다."),
        "{text}"
    );
    let asked = json!({"type":"order-computer","computer":"b","order":"pause"});
    assert_eq!(app.commands().last().unwrap(), &asked);
    for (wrong, code) in [("a", "own_computer"), ("nobody", "unknown_computer")] {
        let (_, text) = app.run(true, &format!("computers pause {wrong}")).await;
        assert!(text.contains(code), "{text}");
    }
    let (_, text) = App::new("cut").run(true, "computers pause b").await;
    assert!(text.contains("없는 일입니다."), "{text}");
}

#[tokio::test]
async fn requests_carry_what_was_written() {
    let app = App::new("done");
    app.run(true, "collect @Fixture").await;
    app.run(true, "collect @Fixture --switch").await;
    app.run(true, "connect --code-file CODE --name computer")
        .await;
    // The number is told as soon as it is there, and the address where it ended.
    let (_, shown) = app.run(true, "connect nas.home:8081").await;
    assert!(
        shown.contains("012345") && shown.contains("http://nas.home:8081"),
        "{shown}"
    );
    assert!(shown.contains(r#""moved":false"#), "{shown}");
    let (_, shown) = App::new("moved").run(false, "connect nas.home:8081").await;
    assert!(shown.contains("새 주소(http://nas.home:8081)"), "{shown}");
    app.run(true, "connect --stop").await;
    app.run(true, "captions limit --none").await;
    app.run(true, "captions retry").await;
    let (_, shown) = app.run(false, "captions retry 386113").await;
    assert!(shown.contains("386113") && shown.contains("글이 너무 깁니다"));
    assert_eq!(
        app.commands(),
        [
            json!({"type":"select-profile","name":"fixture"}),
            json!({"type":"collect"}),
            json!({"type":"switch-profile","name":"fixture"}),
            json!({"type":"enroll","code":"fixture-code","computer":"computer"}),
            json!({"type":"enroll","code":"nas.home:8081","computer":"desk"}),
            json!({"type":"enroll-stop"}),
            json!({"type":"caption-limit","seconds":null}),
            json!({"type":"caption-retry","photos":null}),
            json!({"type":"caption-retry","photos":[386113]}),
        ]
    );
    let logs = std::fs::read_to_string(app.folder.path().join("Operations/logs/cli.jsonl"));
    let logs = logs.unwrap();
    assert!(logs.contains("app connect") && !logs.contains("fixture-code"));
}

/// Everything that may not leave the app, where it would come from.
const SECRETS: [&str; 6] = [
    "hidden-word",
    "hiddencookie",
    "hiddensignature",
    "aGlkZGVucGljdHVyZQ",
    "fixture-token",
    "012345",
];

fn report(folder: &Path) -> String {
    let mut files = std::fs::read_dir(folder.join("Operations/reports")).unwrap();
    std::fs::read_to_string(files.next().unwrap().unwrap().path()).unwrap()
}

#[tokio::test]
async fn a_report_tells_everything_but_secrets_and_photos() {
    let app = App::new("secrets");
    let logs = app.folder.path().join("Operations/logs");
    for fields in [
        json!({"code": "engine_failed", "request_id": "11111111-1111-4111-8111-111111111111",
            "message": "GET https://cdn.invalid/a.jpg?oh=hiddensignature failed", "cookie": "hiddencookie"}),
        json!({"code": "engine_failed", "message": "Cookie: a=1; b=hiddencookie",
            "body": {"password": "hidden-word", "photo": "data:image/jpeg;base64,aGlkZGVucGljdHVyZQ"}}),
    ] {
        muselens_logs::append(&logs, "app", "ERROR", fields).unwrap();
    }
    let (exit, told) = app.run(false, "report").await;
    assert_eq!(exit, Exit::Ok, "{told}");
    let written = report(app.folder.path());
    for known in [
        "[정상] 앱",
        "[정상] 서버 연결: 연결됨",
        "Fixture PC",
        "끝나는 때",
        "클라이언트 0.0.0",
        "24시간 동안 2번",
        "[확인 필요] 앱의 파일",
        "[확인 필요] 버전",
        "서버가 이 앱보다 이전 버전입니다",
        "settings.json.broken",
        "engine_failed",
    ] {
        assert!(told.contains(known), "{known}: {told}");
        assert!(written.contains(known), "{known}: {written}");
    }
    assert!(written.contains("11111111-1111-4111-8111-111111111111"));
    for secret in SECRETS {
        assert!(!told.contains(secret), "{secret}: {told}");
        assert!(!written.contains(secret), "{secret}: {written}");
    }
}

#[tokio::test]
async fn a_report_is_made_without_the_app_and_says_when_it_cannot_be_kept() {
    let folder = tempfile::tempdir().unwrap();
    assert_eq!(run(folder.path(), true, "report").await.0, Exit::Away);
    let logs = folder.path().join("Operations/logs");
    muselens_logs::append(&logs, "app", "ERROR", json!({"code": "app_failed"})).unwrap();
    let (exit, told) = run(folder.path(), false, "report").await;
    assert_eq!(exit, Exit::Ok, "{told}");
    assert!(told.contains("[확인 필요] 앱") && told.contains("app_failed"));
    assert!(report(folder.path()).contains("app_failed"));

    // The oldest ones go, and what is not a report stays.
    let reports = folder.path().join("Operations/reports");
    for old in 10..50 {
        std::fs::write(
            reports.join(format!("muselens-report-20200101-0000{old}.txt")),
            "",
        )
        .unwrap();
    }
    std::fs::write(reports.join("muselens-report-mine.txt"), "").unwrap();
    assert_eq!(run(folder.path(), true, "report").await.0, Exit::Ok);
    let left = std::fs::read_dir(&reports).unwrap().count();
    assert_eq!(left, 31);
    assert!(reports.join("muselens-report-mine.txt").exists());
    assert!(!reports.join("muselens-report-20200101-000010.txt").exists());

    std::fs::remove_dir_all(&reports).unwrap();
    std::fs::write(&reports, "").unwrap();
    let (exit, told) = run(folder.path(), true, "report").await;
    assert_eq!(exit, Exit::Refused);
    assert!(
        told.contains("not_written") && told.contains("app_failed"),
        "{told}"
    );
}

/// It said that it opened a post for as long as it waited.
#[tokio::test]
async fn the_status_tells_a_wait_between_two_posts() {
    let app = App::new("turn");
    for command in ["status", "report"] {
        let (_, text) = app.run(false, command).await;
        assert!(text.contains("다른 컴퓨터 차례를 기다리는 중"), "{text}");
        assert!(!text.contains("포스트를 열어"), "{text}");
    }
}

#[tokio::test]
async fn waiting_ends_as_the_collection_does() {
    for (state, exit, code) in [
        ("idle", Exit::Ok, ""),
        ("paused", Exit::Refused, "paused"),
        ("needs_you", Exit::Owner, "needs_owner"),
        // The stand-in closes the connection while the app still works.
        ("working", Exit::Away, "not_reachable"),
    ] {
        let (ended, text) = App::new(state).run(true, "wait").await;
        assert_eq!(ended, exit, "{state}: {text}");
        assert!(text.contains(code), "{state}: {text}");
    }
    let (ended, text) = App::new("idle").run(true, "collect --wait").await;
    assert_eq!(ended, Exit::Refused, "it never began: {text}");
}

#[tokio::test]
async fn an_app_that_ends_before_its_answer_leaves_a_question_not_a_riddle() {
    let app = App::new("killed");
    for command in ["status", "theme dark"] {
        let (exit, text) = app.run(true, command).await;
        assert_eq!(exit, Exit::Away, "{command}: {text}");
        assert!(text.contains("cut_off"), "{command}: {text}");
    }
}

#[tokio::test]
async fn a_trial_that_was_cut_off_still_shows_its_numbers() {
    let app = App::new("cut");
    let (exit, shown) = app.run(false, "photo-trial show --from 0.2").await;
    assert_eq!(exit, Exit::Ok);
    assert!(
        shown.contains("NAS") && shown.contains("0.2부터면 2장"),
        "{shown}"
    );
    let (exit, text) = app.run(true, "photo-trial start --wait").await;
    assert_eq!(exit, Exit::Refused);
    assert!(
        text.contains("storage_away") && text.contains("0.9"),
        "{text}"
    );
}

#[tokio::test]
async fn a_setting_without_a_value_tells_how_it_is() {
    let app = App::new("done");
    for (words, expected) in [
        ("auto-resume", "켜져 있습니다"),
        ("auto-minimize", "3분 동안"),
        ("theme", "어둡게"),
        ("language", "한국어"),
        ("ticker", "알려 주지 않았습니다"),
    ] {
        let (exit, told) = app.run(false, words).await;
        assert_eq!(exit, Exit::Ok);
        assert!(told.contains(expected), "{words}: {told}");
    }
    let (_, told) = app.run(true, "auto-minimize").await;
    assert_eq!(told.trim(), r#"{"minutes":3}"#);
    assert!(app.commands().is_empty(), "to look changes nothing");
}

#[tokio::test]
async fn each_profile_says_where_its_picture_is_from() {
    let (exit, text) = App::new("done").run(false, "faces").await;
    assert_eq!(exit, Exit::Ok);
    let [_, server, own, none] = text.lines().collect::<Vec<_>>()[..] else {
        panic!("{text}")
    };
    assert!(server.contains("fixture (Fixture)") && server.contains("서버"));
    assert!(own.contains("other") && own.contains("이 컴퓨터"));
    assert!(none.contains("third") && none.contains("첫 글자"));
    let (_, late) = App::new("old").run(false, "faces").await;
    assert!(
        late.contains("서버가 지금 사진을 주지 않았습니다"),
        "{late}"
    );
    let (_, plain) = App::new("done").run(true, "faces").await;
    assert!(plain.contains(r#""from":"server""#) && plain.contains(r#""told":true"#));
}

#[tokio::test]
async fn photos_that_were_not_saved_are_listed_by_profile() {
    let app = App::new("done");
    let (_, all) = app.run(false, "dropped").await;
    assert!(
        all.contains("0.223")
            && all.contains("다음 수집 때")
            && all.contains("/pictures/other.jpg"),
        "{all}"
    );
    let (exit, one) = app.run(true, "dropped --profile fixture").await;
    assert_eq!(exit, Exit::Ok);
    assert!(one.contains("Abc_1") && !one.contains("other"), "{one}");
    let (_, none) = app.run(false, "dropped --profile nobody").await;
    assert!(none.contains("없음"), "{none}");
}

#[tokio::test]
async fn refusals_and_absence_have_their_own_ends() {
    let app = App::new("done");
    let (exit, text) = app.run(true, "theme light").await;
    assert_eq!(exit, Exit::Refused);
    assert!(text.contains("nothing_to_do") && text.contains("words of the app"));
    assert_eq!(app.run(true, "switch-account").await.0, Exit::Owner);
    assert_eq!(app.commands().len(), 1, "nothing was asked without a yes");

    // It is there and says nothing, so no other copy is started that would end it.
    let busy = tempfile::tempdir().unwrap();
    let control = busy.path().join("Operations/Control");
    std::fs::create_dir_all(&control).unwrap();
    let address = control.join("app.sock");
    let known = json!({"address": address, "token": "fixture-token"});
    std::fs::write(control.join("control.json"), known.to_string()).unwrap();
    let _listener = UnixListener::bind(address).unwrap();
    let (exit, text) = run(busy.path(), true, "start --program /bin/true").await;
    assert_eq!(exit, Exit::Away);
    assert!(text.contains("not_answering"));

    let name = "가".repeat(65);
    let long = app
        .run(true, &format!("connect nas.home --name {name}"))
        .await;
    assert_eq!(long.0, Exit::Usage);

    let empty = tempfile::tempdir().unwrap();
    assert_eq!(run(empty.path(), true, "status").await.0, Exit::Away);
    let missing = "start --program /nowhere/app";
    assert_eq!(run(empty.path(), true, missing).await.0, Exit::Usage);
    // Linux and macOS keep them in different places.
    let system = |name| {
        let mut places = ["/bin", "/usr/bin"]
            .map(|place| Path::new(place).join(name))
            .into_iter();
        places
            .find(|path| path.exists())
            .unwrap()
            .display()
            .to_string()
    };
    let ending = format!("start --program {}", system("false"));
    assert_eq!(run(empty.path(), true, &ending).await.0, Exit::Away);
    let silent = format!("start --timeout 1 --program {}", system("true"));
    assert_eq!(run(empty.path(), true, &silent).await.0, Exit::Late);
    assert!(std::fs::read_dir(empty.path()).unwrap().next().is_none());
}
