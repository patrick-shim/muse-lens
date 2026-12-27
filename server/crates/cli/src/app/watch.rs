//! What the app does: once, continuously, or until it is done.
use super::channel;
use crate::{
    outcome::{Done, Exit, Failure, Out},
    show::{self, text},
};
use muselens_core::situations::{Situation, WHEN, Words};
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

/// The words of a situation. The name of a newer app is told as it is.
pub(super) fn why(name: &Value) -> Option<String> {
    let name = name.as_str()?;
    Some(Situation::named(name).map_or_else(
        || name.to_owned(),
        |situation| {
            let Words {
                title,
                doing,
                you_can,
                ..
            } = situation.words();
            let doing = doing.replace(WHEN, "때가 되면");
            format!("{title}. {doing} {}", you_can.unwrap_or_default())
                .trim_end()
                .to_owned()
        },
    ))
}

/// The same as the card behind the version in the window.
pub(super) fn version(view: &Value) -> String {
    let (version, build) = (text(&view["version"]), text(&view["build"]));
    let mut lines = vec![format!("앱 버전: {version} (빌드 {build})")];
    if let Some(server) = view["serverVersion"].as_str() {
        lines.push(format!("서버 버전: {server}"));
    }
    let update = &view["update"];
    if let (Some(title), Some(more)) = (update["title"].as_str(), update["text"].as_str()) {
        lines.push(format!("업데이트: {title}. {more}"));
    }
    let notes = view["notes"].as_array().into_iter().flatten();
    let notes: Vec<_> = notes.map(|note| format!("  {}", text(note))).collect();
    if !notes.is_empty() {
        lines.push("이번 버전에서 바뀐 것:".into());
        lines.extend(notes);
    }
    lines.join("\n")
}

/// How busy the computer is. What it does not tell is left out.
pub(super) fn machine(reading: &Value) -> String {
    let share = |value: &Value| value.as_f64().map(|share| format!("{:.0}%", share * 100.0));
    let bytes = |value: &Value| {
        value.as_f64().map(|bytes| match bytes {
            0.0..1e6 => format!("{:.0} KB", bytes / 1e3),
            1e6..1e9 => format!("{:.1} MB", bytes / 1e6),
            1e9..1e12 => format!("{:.1} GB", bytes / 1e9),
            _ => format!("{:.2} TB", bytes / 1e12),
        })
    };
    let (memory, disk, network) = (&reading["memory"], &reading["disk"], &reading["network"]);
    let of = |part: &Value, all: &Value| Some(format!("{} / {}", bytes(part)?, bytes(all)?));
    let each = |value: &Value| bytes(value).map(|bytes| bytes + "/s");
    let disk_name = if disk["ssd"] == true {
        "SSD"
    } else {
        "디스크"
    };
    [
        ("CPU".to_owned(), share(&reading["cpu"])),
        ("GPU".to_owned(), share(&reading["gpu"])),
        ("메모리".to_owned(), of(&memory["used"], &memory["total"])),
        (
            format!("{disk_name} 남음"),
            of(&disk["free"], &disk["total"]),
        ),
        (format!("{disk_name} 읽기"), each(&disk["read"])),
        (format!("{disk_name} 쓰기"), each(&disk["written"])),
        ("네트워크 받기".to_owned(), each(&network["received"])),
        ("네트워크 보내기".to_owned(), each(&network["sent"])),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some(format!("{name}: {}", value?)))
    .collect::<Vec<_>>()
    .join("\n")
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
    if let Some(why) = why(&run["situation"]) {
        add("이유", why);
    }
    add("언제까지", moment(&run["until"]));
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
    if let Some(trouble) = why(&engine["trouble"]) {
        add("서버 문제", trouble);
    }
    add("앱 버전", text(&view["version"]));
    add("서버 버전", text(&view["serverVersion"]));
    add("업데이트", text(&view["update"]["title"]));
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
        let facts = json!({"run": run});
        Some(Err(Failure::new(exit, code, message).with(facts)))
    };
    match run["state"].as_str() {
        Some("idle") if asked => {
            stands(Exit::Refused, "stopped", "시작하기 전에 멈췄습니다.".into())
        }
        Some("idle" | "done") => Some(Ok(())),
        Some("paused") => stands(Exit::Refused, "paused", "일시정지되어 있습니다.".into()),
        Some("needs_you") => {
            let why = why(&run["situation"]).unwrap_or_else(|| "앱을 확인해 주세요.".into());
            stands(Exit::Owner, "needs_owner", why)
        }
        _ => None,
    }
}

pub(super) async fn wait(folder: &Path, seconds: u64, asked: bool, out: &Out) -> Done {
    let view = until(folder, seconds, |view| collected(view, asked)).await?;
    out.tell(&view, || words(&view));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_comes_with_what_is_new_and_whether_it_is_the_newest() {
        let mut view = json!({
            "version": "0.00.14", "build": 164, "notes": ["빨라짐"], "serverVersion": "0.00.14",
            "update": {"state": "latest", "title": "최신 버전입니다", "text": "저절로 바뀝니다.", "now": false},
        });
        assert_eq!(
            version(&view),
            "앱 버전: 0.00.14 (빌드 164)\n서버 버전: 0.00.14\n업데이트: 최신 버전입니다. 저절로 바뀝니다.\n이번 버전에서 바뀐 것:\n  빨라짐"
        );
        for unknown in ["serverVersion", "update", "notes"] {
            view[unknown] = Value::Null;
        }
        assert_eq!(version(&view), "앱 버전: 0.00.14 (빌드 164)");
    }
}
