//! What the app does: once, continuously, or until it is done.
use super::channel;
use crate::{
    outcome::{Done, Exit, Failure, Out},
    shared::show::{self, text},
};
use muselens_core::base::situations::Unread;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

fn posts(run: &Value) -> String {
    match &run["postsTotal"] {
        Value::Null => format!("{}개", run["postsDone"]),
        total => format!("{}/{total}개", run["postsDone"]),
    }
}

pub(super) fn state(name: &Value) -> &str {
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

/// What the app does just now, in the words of its window. A step of a newer app is told by its name.
fn step(name: &Value) -> String {
    match name.as_str() {
        Some("prepare") => "시작할 준비를 하는 중",
        Some("find") => "포스트 목록을 훑어보는 중",
        Some("open") => "포스트를 열어 보는 중",
        Some("download") => "사진을 내려받는 중",
        Some("compare") => "이미 있는 사진인지 확인하는 중",
        Some("person") => "사람이 있는지 확인하는 중",
        Some("send") => "사진을 저장하는 중",
        Some("check") => "잘 저장됐는지 확인하는 중",
        Some("stop") => "하던 사진까지 마무리하고 멈추는 중",
        _ => return text(name),
    }
    .into()
}

/// The photos of this collection, in the order in which they go through it.
fn photos(counts: &Value) -> String {
    [
        ("downloaded", "내려받음"),
        ("noPerson", "사람 없음"),
        ("kept", "이미 있음"),
        ("saved", "저장"),
        ("captioned", "캡션 씀"),
    ]
    .into_iter()
    .filter(|(key, _)| counts[key].is_number())
    .map(|(key, name)| format!("{name} {}", counts[key]))
    .collect::<Vec<_>>()
    .join(", ")
}

/// How the app stands with the server, and whether that is well.
pub(super) fn connection(name: &Value) -> (String, Option<bool>) {
    let (words, well) = match name.as_str() {
        Some("connected") => ("연결됨", Some(true)),
        Some("checking") => ("확인하는 중", None),
        Some("problem") => ("연결되지 않음", Some(false)),
        Some("unread") => ("답을 읽지 못함", Some(false)),
        Some("needs_code") => ("서버 주소를 넣어야 함", Some(false)),
        _ => return (text(name), None),
    };
    (words.into(), well)
}

fn moment(milliseconds: &Value) -> String {
    milliseconds
        .as_i64()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map_or_else(|| "-".into(), show::when)
}

/// When a wait ends, and how long that still takes.
pub(super) fn ends(until: &Value) -> String {
    let left = until
        .as_i64()
        .map(|until| (until - chrono::Utc::now().timestamp_millis()) / 60_000)
        .filter(|minutes| *minutes > 0);
    let when = moment(until);
    left.map_or(when.clone(), |left| {
        format!("{when} ({}시간 {}분 남음)", left / 60, left % 60)
    })
}

/// What Instagram answered, only as far as it was really received.
pub(super) fn refusal(refusal: &Value) -> Option<String> {
    let answer = match refusal["source"].as_str()? {
        "notice" => "요청이 너무 많다는 안내 화면",
        "photo" => "HTTP 429 (Too Many Requests), 사진을 받을 때",
        _ => "HTTP 429 (Too Many Requests)",
    };
    let said = refusal["said"].as_str();
    if refusal["over"] == true {
        return Some(format!(
            "마지막으로 막힌 때 {} ({answer}), 이 앱에서 그 뒤로 막힌 적 없음",
            moment(&refusal["at"])
        ));
    }
    let named = refusal["retryAfter"].is_number();
    Some(format!(
        "{answer}{}, {}에 받음{}",
        said.map(|said| format!(" \"{said}\"")).unwrap_or_default(),
        moment(&refusal["at"]),
        if named {
            format!(
                ", 인스타그램이 말한 시각 {}",
                moment(&refusal["retryAfter"])
            )
        } else {
            String::new()
        }
    ))
}

/// `, 만든 때 …`, where it is known.
fn made(at: &Value) -> String {
    if at.is_null() {
        String::new()
    } else {
        format!(", 만든 때 {}", moment(at))
    }
}

/// A version with its build, where it is known: one version is built many times.
fn numbers(version: &Value, build: &Value) -> String {
    match build.as_u64() {
        Some(build) => format!("{} (빌드 {build})", text(version)),
        None => text(version),
    }
}

/// The same as the card behind the version in the window.
pub(super) fn version(view: &Value) -> String {
    let mut lines = vec![format!(
        "클라이언트 버전: {}{}",
        numbers(&view["version"], &view["build"]),
        made(&view["made"])
    )];
    if view["serverVersion"].is_string() {
        lines.push(format!(
            "서버 버전: {}{}",
            numbers(&view["serverVersion"], &view["serverBuild"]),
            made(&view["serverMade"])
        ));
    }
    if let Some(database) = view["databaseVersion"].as_u64() {
        lines.push(format!("DB 버전: {database}"));
    }
    let update = &view["update"];
    if let (Some(title), Some(more)) = (update["title"].as_str(), update["text"].as_str()) {
        lines.push(format!("업데이트: {title}. {more}"));
    }
    let ends = view["updates"].as_array().into_iter().flatten();
    let ends: Vec<_> = ends
        .map(|end| {
            let (title, more) = (text(&end["title"]), text(&end["text"]));
            format!("  {}  {title}. {more}", moment(&end["at"]))
        })
        .collect();
    if !ends.is_empty() {
        lines.push("지난 업데이트:".into());
        lines.extend(ends);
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

/// What the server calls this one.
pub(super) fn own_name(computers: &Value) -> Option<String> {
    let own = computers
        .as_array()?
        .iter()
        .find(|row| row["own"] == true)?;
    own["name"].as_str().map(str::to_owned)
}

pub(super) fn computer<'a>(computers: &'a Value, id: &str) -> Option<&'a Value> {
    computers.as_array()?.iter().find(|row| row["id"] == id)
}
/// The number of the one computer beside this one that `wanted` names.
pub(super) fn other_computer(computers: &Value, wanted: &str) -> Result<String, Failure> {
    let named = |row: &&Value| row["name"] == wanted || row["id"] == wanted;
    let rows = computers.as_array().map_or(&[][..], Vec::as_slice);
    let found: Vec<_> = rows.iter().filter(named).collect();
    let refused = |code, words: String| Err(Failure::new(Exit::Refused, code, words));
    match found[..] {
        [one] if one["own"] == true => refused(
            "own_computer",
            "이 컴퓨터에는 시키지 않아도 됩니다. muselens app pause, resume, update install을 쓰세요."
                .into(),
        ),
        [one] => Ok(one["id"].as_str().unwrap_or_default().to_owned()),
        _ => refused(
            "unknown_computer",
            format!("컴퓨터 가운데 {wanted}이(가) 없거나 여럿입니다."),
        ),
    }
}

/// Each computer as the row on the collect screen shows it, in its words.
pub(super) fn computers(computers: &Value) -> String {
    let name = |row: &Value| {
        let own = if row["own"] == true {
            " (이 컴퓨터)"
        } else {
            ""
        };
        text(&row["name"]) + own
    };
    let profile = |row: &Value| match (&row["folder"], &row["profile"]) {
        (Value::String(folder), Value::String(name)) if folder != name => {
            format!("{} ({})", show::clean(name), show::clean(folder))
        }
        (_, name) => text(name),
    };
    let posts = |row: &Value| match (&row["done"], &row["total"]) {
        (_, Value::Null) => "-".to_owned(),
        (done, total) => format!("{} / {total}개", done.as_u64().unwrap_or(0)),
    };
    show::table(
        &[
            ("컴퓨터", &name),
            ("하는 일", &|row| text(&row["words"])),
            ("프로필", &profile),
            ("포스트", &posts),
            ("마지막 연결", &|row| moment(&row["seen"])),
        ],
        computers.as_array().map_or(&[], Vec::as_slice),
    )
}

/// The server as the app knows it: each part, and below them what is wrong.
pub(super) fn health(health: &Value) -> String {
    let list = |name: &str| health[name].as_array().cloned().unwrap_or_default();
    let mut words = match show::situation(&health["trouble"]) {
        Some(trouble) => format!("{trouble}\n"),
        None if list("parts").is_empty() => return "아직 서버의 상태를 모릅니다.".into(),
        None => String::new(),
    };
    if !list("parts").is_empty() {
        words += &show::health(&list("parts"));
    }
    if health["at"].is_number() {
        words += &format!("확인한 때: {}\n", moment(&health["at"]));
    }
    for problem in list("problems") {
        words += &format!("문제: {}\n", show::problem(&problem));
        let files = problem["files"].as_array().cloned().unwrap_or_default();
        words.extend(files.iter().map(|file| format!("  {}\n", text(file))));
    }
    words.trim_end().to_owned()
}

/// `작업실 PC (qwen3-vl:8b), 캡션 쓰는 중`, and why the one that should go first does not write.
pub(super) fn caption_use(captions: &Value) -> Option<String> {
    let using = &captions["use"];
    let [computer, model, state] = ["computer", "model", "text"].map(|name| using[name].as_str());
    let why = using["why"].as_str();
    Some(format!(
        "{} ({}), {}{}",
        computer?,
        model?,
        state?,
        why.map(|why| format!(" ({why})")).unwrap_or_default()
    ))
}

/// The files of the app that could not be read, until the owner has seen it.
pub(super) fn unread(view: &Value) -> Vec<String> {
    let files = view["unread"].as_array().into_iter().flatten();
    files
        .map(|file| {
            let name = file["name"].as_str().unwrap_or_default();
            let said = Unread::named(name).map_or_else(
                || name.to_owned(),
                |unread| {
                    let words = unread.words();
                    let can = words.here().unwrap_or_default();
                    format!("{}. {} {can}", words.title, words.doing)
                },
            );
            let aside = file["aside"].as_str().map(|aside| {
                format!(" 읽지 못한 파일은 앱 데이터 폴더에 '{aside}' 이름으로 남겨 두었습니다.")
            });
            format!(
                "{said}{} ({})",
                aside.unwrap_or_default(),
                moment(&file["at"])
            )
        })
        .collect()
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
    if let Some(why) = show::situation(&run["situation"]) {
        add("이유", why);
    }
    if let Some(site) = run["elsewhere"]["site"].as_str() {
        add(
            "확인할 곳",
            if run["elsewhere"]["opens"] == true {
                format!("{site}, muselens app instagram을 하면 앱의 화면에 열림")
            } else {
                format!(
                    "{site}, 앱이 열지 않는 사이트라 인스타그램 앱이나 웹브라우저에서 확인한 뒤 muselens app resume"
                )
            },
        );
    }
    add("언제까지", ends(&run["until"]));
    add("다시 해 보는 때", ends(&run["triesAt"]));
    add("이어서 받기 전에 쉬는 때", ends(&run["restsUntil"]));
    if let Some(lists) = run["lists"].as_object() {
        add(
            "그때 이어지는 것",
            match lists.get("postsFrom") {
                Some(from) => format!("포스트 목록만 읽고, 사진은 {}부터 받음", moment(from)),
                None => "포스트 목록부터 읽음".into(),
            },
        );
    }
    if let (Some(opened), Some(most)) = (run["day"]["opened"].as_i64(), run["day"]["most"].as_i64())
    {
        add(
            "하루 양",
            format!(
                "최근 24시간에 포스트 {opened}개를 열어 {most}개를 다 씀, 프로필을 바꿔도 같음"
            ),
        );
    }
    if let Some(posts) = run["begins"].get("postsFrom") {
        add(
            "지금 시작하면",
            match run["begins"].get("listsFrom") {
                Some(lists) => format!(
                    "포스트 목록은 {}부터, 사진은 {}부터 받음",
                    moment(lists),
                    moment(posts)
                ),
                None => format!("포스트 목록만 읽고, 사진은 {}부터 받음", moment(posts)),
            },
        );
    }
    if let Some(refusal) = refusal(&run["refusal"]) {
        add("인스타그램에서 받은 오류", refusal);
    }
    let profile = match (&run["profile"], &engine["selected"]) {
        (Value::Null, Value::String(all)) if all.is_empty() => "모두".into(),
        (Value::Null, selected) => text(selected),
        (profile, _) => text(profile),
    };
    add("프로필", profile);
    let chosen = &engine["chosen"];
    if chosen.is_object() {
        let over = if chosen["over"] == true {
            ", 모두 끝남"
        } else {
            ""
        };
        add(
            "고른 프로필의 차례",
            format!("{}/{}{over}", chosen["at"], chosen["all"]),
        );
    }
    if let Some(left) = engine["inTurn"].as_u64() {
        add(
            "모두 받는 차례",
            format!("멈췄던 프로필 {left}개를 더 이어서 받은 뒤 나머지"),
        );
    }
    for missed in engine["missed"].as_array().into_iter().flatten() {
        let why = show::situation(&missed["situation"]).unwrap_or_default();
        add(
            "받지 못한 프로필",
            format!("{}. {why}", text(&missed["name"])),
        );
    }
    add("폴더", text(&run["folder"]));
    add("게시물", posts(run));
    add("하는 일", step(&run["step"]));
    let counts = &engine["photos"]["counts"];
    if counts.is_object() {
        add("사진", photos(counts));
    }
    if let Some(words) = caption_use(&engine["captions"]) {
        add("캡션", words);
    }
    add("서버", connection(&engine["connection"]).0);
    if let Some(trouble) = show::situation(&engine["trouble"]) {
        add("서버 문제", trouble);
    }
    if let Some(mismatch) = show::situation(&view["mismatch"]) {
        add("버전 문제", mismatch);
    }
    let worries = view["health"]["parts"].as_array().into_iter().flatten();
    for part in worries.filter(|part| part["tone"] != "ok") {
        add("서버 상태", text(&part["text"]));
    }
    add("클라이언트 버전", numbers(&view["version"], &view["build"]));
    add(
        "서버 버전",
        numbers(&view["serverVersion"], &view["serverBuild"]),
    );
    add("DB 버전", text(&view["databaseVersion"]));
    add("업데이트", text(&view["update"]["title"]));
    add("알림", text(&view["said"]));
    for file in unread(view) {
        add("앱의 파일", file);
    }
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
                None => return Err(channel::ended()),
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
        Err(channel::ended())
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
            let why =
                show::situation(&run["situation"]).unwrap_or_else(|| "앱을 확인해 주세요.".into());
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
    fn a_collection_of_all_tells_whose_turn_it_is_and_whom_it_missed() {
        let told = words(&json!({
            "run": {"state": "done"},
            "engine": {"selected": "", "inTurn": 2, "missed": [{"name": "sample.account", "situation": "profile_private"}]},
        }));
        assert!(told.contains("멈췄던 프로필 2개를 더"), "{told}");
        assert!(
            told.contains("받지 못한 프로필: sample.account. "),
            "{told}"
        );
    }

    #[test]
    fn what_goes_on_is_told_in_the_words_of_the_window() {
        let told = words(&json!({
            "run": {"state": "working", "step": "find"},
            "engine": {"connection": "connected", "photos": {"counts": {"saved": 2, "noPerson": 1}}},
        }));
        for line in [
            "하는 일: 포스트 목록을 훑어보는 중",
            "사진: 사람 없음 1, 저장 2",
            "서버: 연결됨",
        ] {
            assert!(told.contains(line), "{told}");
        }
    }

    #[test]
    fn the_version_comes_with_what_is_new_and_whether_it_is_the_newest() {
        let mut view = json!({
            "version": "0.00.14", "build": 164, "notes": ["빨라짐"], "serverVersion": "0.00.13", "databaseVersion": 3,
            "update": {"state": "latest", "title": "최신 버전입니다", "text": "저절로 바뀝니다.", "now": false},
        });
        assert_eq!(
            version(&view),
            "클라이언트 버전: 0.00.14 (빌드 164)\n서버 버전: 0.00.13\nDB 버전: 3\n업데이트: 최신 버전입니다. 저절로 바뀝니다.\n이번 버전에서 바뀐 것:\n  빨라짐"
        );
        view["serverBuild"] = json!(168);
        assert!(version(&view).contains("\n서버 버전: 0.00.13 (빌드 168)\n"));
        for unknown in ["serverVersion", "databaseVersion", "update", "notes"] {
            view[unknown] = Value::Null;
        }
        assert_eq!(version(&view), "클라이언트 버전: 0.00.14 (빌드 164)");
        view["made"] = json!(1_798_416_000_000_i64);
        assert!(version(&view).starts_with("클라이언트 버전: 0.00.14 (빌드 164), 만든 때 202"));
        view["updates"] = json!([{"worked": false, "at": 1_798_416_000_000_i64, "title": "0.00.15 버전에서 앞 버전으로 돌아왔습니다", "text": "까닭."}]);
        let told = version(&view);
        assert!(told.contains("\n지난 업데이트:\n  "), "{told}");
        assert!(
            told.ends_with("0.00.15 버전에서 앞 버전으로 돌아왔습니다. 까닭."),
            "{told}"
        );
    }
}
