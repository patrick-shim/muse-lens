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
    "open",
    "open collect",
    "open captions",
    "open profiles",
    "open history",
    "open settings",
    "status",
    "wait --timeout 5",
    "choose @Fixture",
    "choose --all",
    "collect",
    "collect fixture --wait --timeout 5",
    "collect --all",
    "pause",
    "stop",
    "resume",
    "resume --wait",
    "retry",
    "cancel-wait",
    "connect --code-file CODE --name computer",
    "check",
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
    "captions show",
    "captions setup",
    "captions setup --model model",
    "captions save 1 --address http://computer:11434 --model model",
    "captions remove 1",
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
    "photo-trial start",
    "photo-trial start --count 20 --wait --timeout 5",
    "photo-trial show",
    "photo-trial show --from 0.2",
    "photo-trial stop",
    "auto-resume on",
    "notify off",
    "ticker off",
    "machine",
    "update show",
    "update install",
    "theme dark",
    "gallery",
    "dismiss",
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
    json!({"version":"0.0.0","run":{"state":state,"postsDone":3,"postsTotal":9,"profile":"fixture"},
            "speed":{"speed":"normal","busy":false,"used":[{"last_hour":{"posts":1,"lists":2},
                "last_24_hours":{"posts":3,"lists":4},"busiest_hour":{"posts":5,"lists":6}}],
                "offers":[{"speed":"normal","minutes_for_100_posts":30,"posts_a_day":300}]},
        "trial":{"state":"ended"},"choice":{"choice":"any_trace","judged":{"all":3,"any_trace":2,"person":1}},
        "engine":{"connection":"connected","selected":"fixture",
            "captions":{"computers":[{"slot":1,"address":"http://c:1","model":"m","status":"s"}],"limit":null,
                "given_up":[{"id":386113,"reason":"글이 너무 깁니다","text":"Too long","at":5}],"given_up_total":1}},
        "history":[{"at":1_700_000_000_000_i64,"tone":"ok","text":"event"}]})
}

async fn answer(request: Value, state: &str, stream: &mut (impl AsyncWriteExt + Unpin)) {
    let mut say = async |answer: Value| {
        let _ = stream.write_all(format!("{answer}\n").as_bytes()).await;
    };
    match request["ask"].as_str().unwrap() {
        "view" => say(json!({"ok":true,"view":view(state)})).await,
        "watch" => {
            say(json!({"ok":true,"view":view("working")})).await;
            say(json!({"ok":true,"view":view(state)})).await;
        }
        "machine" => {
            say(
                json!({"ok":true,"reading":{"cpu":0.25,"memory":{"used":3,"total":9},
                "network":{"received":1500,"sent":0}}}),
            )
            .await;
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
                assert!(request["body"]["request_id"].is_string());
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
                    serde_json::from_str::<Value>(line).is_ok(),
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
async fn requests_carry_what_was_written() {
    let app = App::new("done");
    app.run(true, "collect @Fixture").await;
    app.run(true, "connect --code-file CODE --name computer")
        .await;
    app.run(true, "captions limit --none").await;
    app.run(true, "captions retry").await;
    let (_, shown) = app.run(false, "captions retry 386113").await;
    assert!(shown.contains("386113") && shown.contains("글이 너무 깁니다"));
    assert_eq!(
        app.commands(),
        [
            json!({"type":"select-profile","name":"fixture"}),
            json!({"type":"collect"}),
            json!({"type":"enroll","code":"fixture-code","computer":"computer"}),
            json!({"type":"caption-limit","seconds":null}),
            json!({"type":"caption-retry","photos":null}),
            json!({"type":"caption-retry","photos":[386113]}),
        ]
    );
    let logs = std::fs::read_to_string(app.folder.path().join("Operations/logs/cli.jsonl"));
    let logs = logs.unwrap();
    assert!(logs.contains("app connect") && !logs.contains("fixture-code"));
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
