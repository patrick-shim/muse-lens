//! What the app does: once, continuously, or until it is done.
use super::channel;
use crate::{
    outcome::{Done, Exit, Failure, Out},
    show::{self, text},
};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

fn posts(run: &Value) -> String {
    match &run["postsTotal"] {
        Value::Null => format!("{}개", run["postsDone"]),
        total => format!("{}/{total}개", run["postsDone"]),
    }
}

fn state(name: &Value) -> &str {
    match name.as_str().unwrap_or_default() {
        "idle" => "쉬는 중",
        "working" => "받는 중",
        "paused" => "일시정지",
        "waiting" => "기다리는 중",
        "needs_you" => "주인이 볼 일이 있음",
        "done" => "끝남",
        other => other,
    }
}

fn moment(milliseconds: &Value) -> String {
    milliseconds
        .as_i64()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map_or_else(|| "-".into(), show::when)
}

pub(super) fn words(view: &Value) -> String {
    let run = &view["run"];
    let engine = &view["engine"];
    let mut lines = vec![format!("상태: {}", state(&run["state"]))];
    let mut add = |name: &str, value: String| {
        if value != "-" {
            lines.push(format!("{name}: {value}"));
        }
    };
    add("이유", text(&run["situation"]));
    add("언제까지", moment(&run["until"]));
    for part in ["problem", "waits"] {
        if engine[part].is_object() {
            let title = text(&engine[part]["title"]);
            add("설명", format!("{title}. {}", text(&engine[part]["text"])));
        }
    }
    let profile = match (&run["profile"], &engine["selected"]) {
        (Value::Null, Value::String(all)) if all.is_empty() => "모두".into(),
        (Value::Null, selected) => text(selected),
        (profile, _) => text(profile),
    };
    add("프로필", profile);
    add("폴더", text(&run["folder"]));
    add("게시물", posts(run));
    add("하는 일", text(&run["step"]));
    if let Value::Object(counts) = &engine["photos"]["counts"] {
        let all: Vec<String> = counts
            .iter()
            .map(|(name, count)| format!("{name} {count}"))
            .collect();
        add("사진", all.join(", "));
    }
    add("서버", text(&engine["connection"]));
    add("앱 버전", text(&view["version"]));
    add("서버 버전", text(&view["serverVersion"]));
    add("새 버전", text(&view["update"]["text"]));
    add("알림", text(&view["said"]));
    let recent = [&engine["recent"], &view["history"]]
        .into_iter()
        .find_map(|list| list.as_array().filter(|list| !list.is_empty()));
    for event in recent.into_iter().flatten().take(5) {
        lines.push(format!(
            "  {}  {}",
            moment(&event["at"]),
            text(&event["text"])
        ));
    }
    lines.join("\n")
}

pub(super) async fn status(folder: &Path, watch: bool, out: &Out) -> Done {
    if !watch {
        let answer = channel::ask(folder, json!({"ask": "view"})).await?;
        out.tell(&answer["view"], || words(&answer["view"]));
        return Ok(());
    }
    let mut answers = channel::open(folder, json!({"ask": "watch"})).await?;
    loop {
        tokio::select! {
            answer = answers.next() => match answer? {
                Some(answer) => out.tell(&answer["view"], || words(&answer["view"]) + "\n"),
                None => return Err(Failure::away("앱이 닫혔습니다.")),
            },
            _ = crate::interrupted() => return Ok(()),
        }
    }
}

/// Follow the app until `settled` says how it ended. The view of that moment is returned.
pub(super) async fn until(
    folder: &Path,
    seconds: u64,
    settled: impl Fn(&Value) -> Option<Done>,
) -> Result<Value, Failure> {
    let mut last = Value::Null;
    let follow = async {
        let mut answers = channel::open(folder, json!({"ask": "watch"})).await?;
        while let Some(mut answer) = answers.next().await? {
            last = answer["view"].take();
            if let Some(end) = settled(&last) {
                return end;
            }
        }
        Err(Failure::away("앱이 닫혔습니다."))
    };
    let end = tokio::select! {
        end = tokio::time::timeout(Duration::from_secs(seconds), follow) => end,
        _ = crate::interrupted() => return Err(Failure::new(
            Exit::Late, "interrupted", "기다리기를 그만두었습니다. 앱은 계속 일합니다.")),
    };
    match end {
        Ok(end) => end.map(|()| last),
        Err(_) => Err(Failure::new(
            Exit::Late,
            "still_working",
            "기다리는 동안 끝나지 않았습니다. 앱은 계속 일합니다.",
        )
        .with(json!({"run": last["run"]}))),
    }
}

/// How a collection ended, or nothing while it goes on or waits to go on by itself. One that
/// was `asked` for has to have been done, and is not when the app only rests.
fn collected(view: &Value, asked: bool) -> Option<Done> {
    let run = &view["run"];
    let stands = |exit, code, message: String| {
        let facts = json!({"run": run, "problem": view["engine"]["problem"]});
        Some(Err(Failure::new(exit, code, message).with(facts)))
    };
    match run["state"].as_str() {
        Some("idle") if asked => {
            stands(Exit::Refused, "stopped", "시작하기 전에 멈췄습니다.".into())
        }
        Some("idle" | "done") => Some(Ok(())),
        Some("paused") => stands(Exit::Refused, "paused", "일시정지되어 있습니다.".into()),
        Some("needs_you") => {
            let why = match &view["engine"]["problem"]["title"] {
                Value::Null => match run["situation"].as_str() {
                    Some("sign_in") => "앱 창에서 인스타그램에 로그인해야 합니다".into(),
                    Some("check_screen") => "앱 창에서 인스타그램의 확인에 답해야 합니다".into(),
                    _ => text(&run["situation"]),
                },
                title => text(title),
            };
            stands(Exit::Owner, "needs_owner", format!("{why}."))
        }
        _ => None,
    }
}

pub(super) async fn wait(folder: &Path, seconds: u64, asked: bool, out: &Out) -> Done {
    let view = until(folder, seconds, |view| collected(view, asked)).await?;
    out.tell(&view, || words(&view));
    Ok(())
}
