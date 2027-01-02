//! What the app does: once, continuously, or until it is done.
use super::channel;
use crate::{
    outcome::{Done, Exit, Failure, Out},
    shared::show::{self, text},
};
use muselens_core::base::situations::Unread;
use muselens_language::say;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

fn posts(run: &Value) -> String {
    match &run["postsTotal"] {
        Value::Null => say!("{count} post|{count} posts", count = run["postsDone"]),
        total => say!("{done} of {total}", done = run["postsDone"], total),
    }
}

/// Work that stands only because the app was closed in the middle of it. Nobody paused it.
fn closed(run: &Value) -> bool {
    run["closed"] == true
}

pub(super) fn state(run: &Value) -> &str {
    match run["state"].as_str().unwrap_or_default() {
        "paused" if closed(run) => say!("Stopped halfway"),
        "idle" => say!("Resting"),
        "working" => say!("Collecting"),
        "paused" => say!("Paused"),
        "waiting" => say!("Waiting"),
        "needs_you" => say!("The owner is needed"),
        "done" => say!("Done"),
        other => other,
    }
}

/// What the app does just now, in the words of its window. A step of a newer app is told by its name.
fn step(name: &Value) -> String {
    match name.as_str() {
        Some("prepare") => say!("Getting ready to begin"),
        Some("find") => say!("Looking through the list of posts"),
        Some("open") => say!("Opening a post"),
        Some("download") => say!("Downloading photos"),
        Some("compare") => say!("Checking whether the photos are there already"),
        Some("person") => say!("Checking whether a person is on them"),
        Some("send") => say!("Saving photos"),
        Some("check") => say!("Checking that they were saved well"),
        Some("stop") => say!("Finishing the photos at hand and stopping"),
        _ => return text(name),
    }
    .into()
}

/// Why nothing is opened just now although work goes on, and until when.
pub(super) fn pause(run: &Value) -> Option<String> {
    let pause = &run["pause"];
    let until = pause["until"].as_i64()?;
    if until <= chrono::Utc::now().timestamp_millis() {
        return None;
    }
    let time = moment(&pause["until"]);
    Some(match pause["situation"].as_str() {
        _ if pause["turn"] == true => say!(
            "Waiting for the turn of another computer, until {time} at the earliest",
            time
        ),
        Some("rest") => say!("Resting until {time}", time),
        Some("too_many_requests") => {
            say!(
                "Resting until {time}, because Instagram refused requests",
                time
            )
        }
        _ => say!("Waiting until {time} to protect the account", time),
    })
}

/// The photos of this collection, in the order in which they go through it.
fn photos(counts: &Value) -> String {
    [
        ("downloaded", say!("Downloaded")),
        ("noPerson", say!("Nobody on it")),
        ("kept", say!("There already")),
        ("saved", say!("Saved")),
        ("captioned", say!("Captions written")),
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
        Some("connected") => (say!("Online"), Some(true)),
        Some("checking") => (say!("Checking"), None),
        Some("problem") => (say!("Not connected"), Some(false)),
        Some("unread") => (say!("The answer could not be read"), Some(false)),
        Some("needs_code") => (say!("The address of the server is needed"), Some(false)),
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
        say!(
            "{when} ({hours} h {minutes} min left)",
            when,
            hours = left / 60,
            minutes = left % 60
        )
    })
}

/// What Instagram answered, only as far as it was really received.
pub(super) fn refusal(refusal: &Value) -> Option<String> {
    let answer = match refusal["source"].as_str()? {
        "notice" => say!("the page that says there were too many requests"),
        "photo" => say!("HTTP 429 (Too Many Requests) for a photo"),
        _ => "HTTP 429 (Too Many Requests)",
    };
    let said = refusal["said"].as_str();
    if refusal["over"] == true {
        return Some(say!(
            "Last refused {time} ({answer}), and not since then in this app",
            time = moment(&refusal["at"]),
            answer
        ));
    }
    let named = refusal["retryAfter"].is_number();
    Some(say!(
        "{answer}{said}, received {time}{named}",
        said = said.map(|said| format!(" \"{said}\"")).unwrap_or_default(),
        time = moment(&refusal["at"]),
        named = if named {
            say!(
                ", until {time} as Instagram said",
                time = moment(&refusal["retryAfter"])
            )
        } else {
            String::new()
        },
        answer
    ))
}

/// `, made …`, where it is known.
fn made(at: &Value) -> String {
    if at.is_null() {
        String::new()
    } else {
        say!(", made {time}", time = moment(at))
    }
}

/// A version with its build, where it is known: one version is built many times.
fn numbers(version: &Value, build: &Value) -> String {
    match build.as_u64() {
        Some(build) => say!("{version} (build {build})", version = text(version), build),
        None => text(version),
    }
}

/// The same as the card behind the version in the window.
pub(super) fn version(view: &Value) -> String {
    let mut lines = vec![say!(
        "Client version: {version}{made}",
        version = numbers(&view["version"], &view["build"]),
        made = made(&view["made"])
    )];
    if view["serverVersion"].is_string() {
        lines.push(say!(
            "Server version: {version}{made}",
            version = numbers(&view["serverVersion"], &view["serverBuild"]),
            made = made(&view["serverMade"])
        ));
    }
    if let Some(database) = view["databaseVersion"].as_u64() {
        lines.push(say!("Database version: {database}", database));
    }
    let update = &view["update"];
    if let (Some(title), Some(more)) = (update["title"].as_str(), update["text"].as_str()) {
        lines.push(say!("Update: {title}. {more}", title, more));
    }
    let ends = view["updates"].as_array().into_iter().flatten();
    let ends: Vec<_> = ends
        .map(|end| {
            let (title, more) = (text(&end["title"]), text(&end["text"]));
            format!("  {}  {title}. {more}", moment(&end["at"]))
        })
        .collect();
    if !ends.is_empty() {
        lines.push(say!("Last update:").into());
        lines.extend(ends);
    }
    let notes = view["notes"].as_array().into_iter().flatten();
    let notes: Vec<_> = notes.map(|note| format!("  {}", text(note))).collect();
    if !notes.is_empty() {
        lines.push(say!("New in this version:").into());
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
        say!("Disk")
    };
    [
        ("CPU".to_owned(), share(&reading["cpu"])),
        ("GPU".to_owned(), share(&reading["gpu"])),
        (
            say!("Memory").to_owned(),
            of(&memory["used"], &memory["total"]),
        ),
        (
            say!("{disk_name} free", disk_name),
            of(&disk["free"], &disk["total"]),
        ),
        (say!("{disk_name} read", disk_name), each(&disk["read"])),
        (
            say!("{disk_name} written", disk_name),
            each(&disk["written"]),
        ),
        (
            say!("Network received").to_owned(),
            each(&network["received"]),
        ),
        (say!("Network sent").to_owned(), each(&network["sent"])),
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
    let refused = |code, words: String| Err(Failure::refused(code, words));
    match found[..] {
        [one] if one["own"] == true => refused(
            "own_computer",
            say!("It is this computer, so you do not have to tell it. Use muselens app pause, resume or update install.")
                .into(),
        ),
        [one] => Ok(one["id"].as_str().unwrap_or_default().to_owned()),
        _ => refused(
            "unknown_computer",
            say!("There is no computer {wanted}, or more than one.", wanted),
        ),
    }
}

/// Where the picture of each profile is from, and whether the server told all of its own.
pub(super) fn faces(told: &Value, faces: &Value) -> String {
    let from = |row: &Value| {
        match row["from"].as_str() {
            Some("server") => say!("The server"),
            Some(_) => say!("This computer"),
            None => say!("None, its first letter is shown"),
        }
        .to_owned()
    };
    let list = show::table(
        &[(say!("Profile"), &profile), (say!("Picture from"), &from)],
        faces.as_array().map_or(&[], Vec::as_slice),
    );
    if told == true {
        return list;
    }
    let late = say!(
        "The server did not give its pictures just now. It does not answer, or it is of an earlier version."
    );
    format!("{list}\n{late}")
}

/// Its name, with that of its folder when that is another.
fn profile(row: &Value) -> String {
    match (&row["folder"], &row["profile"]) {
        (Value::String(folder), Value::String(name)) if folder != name => {
            format!("{} ({})", show::clean(name), show::clean(folder))
        }
        (_, name) => text(name),
    }
}

/// Each computer as the row on the collect screen shows it, in its words.
pub(super) fn computers(computers: &Value) -> String {
    let name = |row: &Value| {
        let own = if row["own"] == true {
            say!(" (this computer)")
        } else {
            ""
        };
        text(&row["name"]) + own
    };
    let posts = |row: &Value| match (&row["done"], &row["total"]) {
        (_, Value::Null) => "-".to_owned(),
        (done, total) => say!("{done} / {total}", done = done.as_u64().unwrap_or(0), total),
    };
    show::table(
        &[
            (say!("Computer"), &name),
            (say!("Now"), &|row| text(&row["words"])),
            (say!("Profile"), &profile),
            (say!("Posts done"), &posts),
            (say!("Last seen"), &|row| moment(&row["seen"])),
        ],
        computers.as_array().map_or(&[], Vec::as_slice),
    )
}

/// The server as the app knows it: each part, and below them what is wrong.
pub(super) fn health(health: &Value) -> String {
    let list = |name: &str| health[name].as_array().cloned().unwrap_or_default();
    let mut words = match show::situation(&health["trouble"]) {
        Some(trouble) => format!("{trouble}\n"),
        None if list("parts").is_empty() => {
            return say!("The state of the server is not known yet.").into();
        }
        None => String::new(),
    };
    if !list("parts").is_empty() {
        words += &show::health(&list("parts"));
    }
    if health["at"].is_number() {
        words += &say!("Checked at: {time}\n", time = moment(&health["at"]));
    }
    for problem in list("problems") {
        words += &say!("Problem: {problem}\n", problem = show::problem(&problem));
        let files = problem["files"].as_array().cloned().unwrap_or_default();
        words.extend(files.iter().map(|file| format!("  {}\n", text(file))));
    }
    words.trim_end().to_owned()
}

/// `Studio PC (qwen3-vl:8b), writing captions`, and why the one that should go first does not write.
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
                say!(" Files that could not be read were kept in the data folder of the app as '{aside}'.", aside)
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
    let mut lines = vec![say!("State: {state}", state = state(run))];
    let mut add = |name: &str, value: String| {
        if value != "-" {
            lines.push(format!("{name}: {value}"));
        }
    };
    if let Some(why) = show::situation(&run["situation"]) {
        add(say!("Reason"), why);
    }
    if closed(run) {
        add(say!("Reason"), say!("The app was closed").into());
        if view["settings"]["autoResume"] == false {
            add(
                say!("Continue by itself after a start"),
                say!("Off. To turn it on: muselens app auto-resume on").into(),
            );
        }
    }
    if let Some(site) = run["elsewhere"]["site"].as_str() {
        add(
            say!("Where to look"),
            if run["elsewhere"]["opens"] == true {
                say!("{site}, opens in the app with muselens app instagram", site)
            } else {
                say!(
                    "{site}. The app does not open this site, so look at it in the Instagram app or a browser, and then muselens app resume",
                    site
                )
            },
        );
    }
    add(say!("Until"), ends(&run["until"]));
    add(say!("Tries again"), ends(&run["triesAt"]));
    add(say!("Rests before it continues"), ends(&run["restsUntil"]));
    if let Some(lists) = run["lists"].as_object() {
        add(
            say!("What continues then"),
            match lists.get("postsFrom") {
                Some(from) => say!(
                    "Only the list of posts, and photos from {time} on",
                    time = moment(from)
                ),
                None => say!("From the list of posts on").into(),
            },
        );
    }
    if let (Some(opened), Some(most)) = (run["day"]["opened"].as_i64(), run["day"]["most"].as_i64())
    {
        add(
            say!("Daily limit"),
            say!(
                "{opened} posts were opened in the last 24 hours, which is all of {most}. It is the same with another profile",
                opened,
                most
            ),
        );
    }
    if let Some(posts) = run["begins"].get("postsFrom") {
        add(
            say!("If it began now"),
            match run["begins"].get("listsFrom") {
                Some(lists) => say!(
                    "The list of posts from {lists} on, photos from {posts} on",
                    lists = moment(lists),
                    posts = moment(posts)
                ),
                None => say!(
                    "Only the list of posts, and photos from {time} on",
                    time = moment(posts)
                ),
            },
        );
    }
    if let Some(refusal) = refusal(&run["refusal"]) {
        add(say!("Error from Instagram"), refusal);
    }
    let profile = match (&run["profile"], &engine["selected"]) {
        (Value::Null, Value::String(all)) if all.is_empty() => say!("All").into(),
        (Value::Null, selected) => text(selected),
        (profile, _) => text(profile),
    };
    add(say!("Profile"), profile);
    let chosen = &engine["chosen"];
    if chosen.is_object() {
        let over = if chosen["over"] == true {
            say!(", all done")
        } else {
            ""
        };
        add(
            say!("Turn of the chosen profiles"),
            format!("{}/{}{over}", chosen["at"], chosen["all"]),
        );
    }
    if let Some(left) = engine["inTurn"].as_u64() {
        add(
            say!("Turn of all profiles"),
            say!(
                "{count} more stopped profile first, then the rest|{count} more stopped profiles first, then the rest",
                count = left
            ),
        );
    }
    for missed in engine["missed"].as_array().into_iter().flatten() {
        let why = show::situation(&missed["situation"]).unwrap_or_default();
        add(
            say!("Profiles that failed"),
            format!("{}. {why}", text(&missed["name"])),
        );
    }
    add(say!("Folder"), text(&run["folder"]));
    add(say!("Posts"), posts(run));
    add(
        say!("Doing"),
        pause(run).unwrap_or_else(|| step(&run["step"])),
    );
    let counts = &engine["photos"]["counts"];
    if counts.is_object() {
        add(say!("Photos"), photos(counts));
    }
    if let Some(words) = caption_use(&engine["captions"]) {
        add(say!("Captions"), words);
    }
    add(say!("Server"), connection(&engine["connection"]).0);
    if let Some(trouble) = show::situation(&engine["trouble"]) {
        add(say!("Problem of the server"), trouble);
    }
    if let Some(mismatch) = show::situation(&view["mismatch"]) {
        add(say!("Problem of the versions"), mismatch);
    }
    let worries = view["health"]["parts"].as_array().into_iter().flatten();
    for part in worries.filter(|part| part["tone"] != "ok") {
        add(say!("State of the server"), text(&part["text"]));
    }
    add(
        say!("Client version"),
        numbers(&view["version"], &view["build"]),
    );
    add(
        say!("Server version"),
        numbers(&view["serverVersion"], &view["serverBuild"]),
    );
    add(say!("Database version"), text(&view["databaseVersion"]));
    add(say!("Update"), text(&view["update"]["title"]));
    add(say!("Notice"), text(&view["said"]));
    for file in unread(view) {
        add(say!("Files of the app"), file);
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
            Exit::Late, "interrupted", say!("Waiting was stopped. The app continues."))),
    };
    match end {
        Ok(end) => end.map(|()| last),
        Err(_) => Err(Failure::new(
            Exit::Late,
            "still_working",
            say!("It did not end in time. The app continues."),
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
        Some("idle") if asked => stands(
            Exit::Refused,
            "stopped",
            say!("It stopped before it began.").into(),
        ),
        Some("idle" | "done") => Some(Ok(())),
        Some("paused") if closed(run) => stands(
            Exit::Refused,
            "paused",
            say!("It stopped when the app was closed.").into(),
        ),
        Some("paused") => stands(Exit::Refused, "paused", say!("It is paused.").into()),
        Some("needs_you") => {
            let why = show::situation(&run["situation"])
                .unwrap_or_else(|| say!("Look at the app.").into());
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
    fn work_that_the_app_was_closed_in_is_not_called_paused() {
        let mut view =
            json!({"run": {"state": "paused", "closed": true}, "settings": {"autoResume": false}});
        let told = words(&view);
        assert!(told.starts_with("상태: 받다가 멈춤\n이유: "), "{told}");
        assert!(told.contains("muselens app auto-resume on"), "{told}");
        view["settings"]["autoResume"] = json!(true);
        assert!(!words(&view).contains("auto-resume"));
        view["run"] = json!({"state": "paused"});
        assert!(words(&view).starts_with("상태: 일시정지\n"));
    }

    #[test]
    fn what_goes_on_is_told_in_the_words_of_the_window() {
        let told = words(&json!({
            "run": {"state": "working", "step": "find", "postsDone": 1},
            "engine": {"connection": "connected", "photos": {"counts": {"saved": 2, "noPerson": 1}}},
        }));
        for line in [
            "하는 일: 포스트 목록을 훑어보는 중",
            "사진: 사람 없음 1, 저장 2",
            "포스트: 1개",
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
