//! One look at everything for whoever has to find a problem: a summary in words, and one file
//! with it, the state of the app and its records. The file stays on this computer. Everything in
//! it went through `for_report`, so it holds no password, token, cookie, signed address or photo.
use super::{channel, watch};
use crate::{
    outcome::{Done, Failure, Out},
    shared::{
        checks::{self, Check},
        logs,
        show::{self, text},
    },
};
use chrono::{Local, Utc};
use muselens_core::{base::security::for_report, computers::app_folder};
use muselens_language::say;
use serde_json::{Map, Value, json};
use std::{
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

/// An app that takes longer does not answer, and the report says so.
const ANSWER: Duration = Duration::from_secs(20);
const REPORTS: usize = 30;

/// What of the state goes along. The rest is pictures, the list of all profiles and texts of
/// captions, which nobody needs to find a problem.
const STATE: [&str; 18] = [
    "version",
    "build",
    "made",
    "serverVersion",
    "serverBuild",
    "serverMade",
    "databaseVersion",
    "serverReachable",
    "mismatch",
    "signedIn",
    "run",
    "settings",
    "speed",
    "health",
    "update",
    "updates",
    "history",
    "unread",
];
const ENGINE: [&str; 9] = [
    "connection",
    "trouble",
    "selected",
    "switching",
    "unfinished",
    "forgetful",
    "instagram",
    "facts",
    "recent",
];
const CAPTIONS: [&str; 10] = [
    "use",
    "computers",
    "mode",
    "waiting",
    "today",
    "given_up_total",
    "stuck",
    "halted",
    "limit",
    "locked",
];

fn only(value: &Value, names: &[&str]) -> Map<String, Value> {
    names
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), value.get(*name)?.clone())))
        .collect()
}

fn state(view: &Value) -> Value {
    let mut state = only(view, &STATE);
    let mut engine = only(&view["engine"], &ENGINE);
    engine.insert("photos".into(), view["engine"]["photos"]["counts"].clone());
    let captions = only(&view["engine"]["captions"], &CAPTIONS);
    engine.insert("captions".into(), captions.into());
    state.insert("engine".into(), engine.into());
    for_report(&state.into())
}

/// The app itself, from how it answered.
fn app(answer: &Result<Value, Failure>) -> Check {
    match answer {
        Ok(_) => Check::new(say!("App"), Some(true), say!("It is running")),
        Err(failure) => Check::new(say!("App"), Some(false), failure.message.clone()),
    }
}

fn engine(view: &Value) -> Check {
    let silent = [
        &view["run"]["situation"],
        &view["health"]["trouble"],
        &view["engine"]["trouble"],
    ]
    .into_iter()
    .find(|name| {
        name.as_str()
            .is_some_and(|name| name.starts_with("engine_"))
    });
    match (
        silent.and_then(show::situation),
        view["health"]["at"].is_number(),
    ) {
        (Some(why), _) => Check::new(say!("Engine"), Some(false), why),
        (None, true) => Check::new(say!("Engine"), Some(true), say!("It answers")),
        (None, false) => Check::new(say!("Engine"), None, say!("Nothing was asked of it yet")),
    }
}

fn server(view: &Value) -> Check {
    let (connection, well) = watch::connection(&view["engine"]["connection"]);
    let text = match show::situation(&view["engine"]["trouble"]) {
        Some(why) => format!("{connection}. {why}"),
        None => connection,
    };
    Check::new(say!("Connection to the server"), well, text)
}

/// The parts of the server that are not well, and the problems that it tells of.
fn health(view: &Value) -> Check {
    let health = &view["health"];
    if let Some(trouble) = show::situation(&health["trouble"]) {
        return Check::new(say!("State of the server"), Some(false), trouble);
    }
    let list = |name: &str| health[name].as_array().cloned().unwrap_or_default();
    if list("parts").is_empty() {
        return Check::new(say!("State of the server"), None, say!("Not known yet"));
    }
    let wrong: Vec<String> = list("parts")
        .iter()
        .filter(|part| part["tone"] != "ok")
        .map(|part| text(&part["text"]))
        .chain(list("problems").iter().map(show::problem))
        .collect();
    if wrong.is_empty() {
        Check::new(
            say!("State of the server"),
            Some(true),
            say!("Nothing is wrong with the server, the database, the NAS and the backup"),
        )
    } else {
        Check::new(say!("State of the server"), Some(false), wrong.join(" · "))
    }
}

fn captions(view: &Value) -> Check {
    let name = say!("Caption computers");
    let captions = &view["engine"]["captions"];
    let stuck = captions["stuck"] == true || captions["halted"].is_string();
    if let Some(using) = watch::caption_use(captions) {
        // `off` is a computer that rests because no photo waits.
        let trouble = captions["use"]["tone"] == "warn";
        return Check::new(name, Some(!stuck && !trouble), using);
    }
    let computers = captions["computers"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if computers.is_empty() {
        return Check::new(name, None, say!("No computer was chosen"));
    }
    let each: Vec<String> = computers
        .iter()
        .map(|computer| {
            let name = [&computer["name"], &computer["address"]];
            let name = name.into_iter().find(|name| name.is_string());
            format!(
                "{} {}",
                name.map(text).unwrap_or_default(),
                text(&computer["status"])
            )
        })
        .collect();
    Check::new(name, Some(!stuck), each.join(", "))
}

/// What is done now, or why nothing is and until when.
fn work(view: &Value) -> Check {
    let run = &view["run"];
    let mut words = watch::state(run).to_owned();
    if let Some(why) = show::situation(&run["situation"]) {
        let _ = write!(words, ". {why}");
    }
    if let Some(pause) = watch::pause(run) {
        let _ = write!(words, ". {pause}");
    }
    if run["until"].is_number() {
        words += &say!(" Until: {time}", time = watch::ends(&run["until"]));
    }
    if let Some(refusal) = watch::refusal(&run["refusal"]) {
        words += &say!(". Error from Instagram: {refusal}", refusal);
    }
    Check::new(say!("Now"), Some(run["state"] != "needs_you"), words)
}

fn versions(view: &Value) -> Check {
    let mut words = say!(
        "Client {version} (build {build})",
        version = text(&view["version"]),
        build = text(&view["build"])
    );
    for (name, value) in [
        (say!("Server"), &view["serverVersion"]),
        ("DB", &view["databaseVersion"]),
    ] {
        if !value.is_null() {
            let _ = write!(words, ", {name} {}", text(value));
        }
    }
    let update = &view["update"];
    if let Some(title) = update["title"].as_str() {
        let _ = write!(words, ". {}", show::clean(title));
    }
    let mismatch = show::situation(&view["mismatch"]);
    if let Some(why) = &mismatch {
        let _ = write!(words, ". {why}");
    }
    Check::new(
        say!("Versions"),
        Some(mismatch.is_none() && update["state"] != "failed"),
        words,
    )
}

/// Only when a file of the app could not be read.
fn unread(view: &Value) -> Option<Check> {
    let files = watch::unread(view);
    (!files.is_empty())
        .then(|| Check::new(say!("Files of the app"), Some(false), files.join(" · ")))
}

fn write(folder: &Path, content: &str) -> io::Result<PathBuf> {
    let reports = folder.join("Operations").join("reports");
    fs::create_dir_all(&reports)?;
    let name = Local::now().format("muselens-report-%Y%m%d-%H%M%S.txt");
    let file = reports.join(name.to_string());
    fs::write(&file, content).inspect_err(|_| {
        // Half a report on a full disk helps nobody.
        let _ = fs::remove_file(&file);
    })?;
    forget(&reports);
    Ok(file)
}

/// Only the newest ones stay. Their names tell the time, and any other file is left alone.
fn forget(reports: &Path) {
    let mut kept: Vec<_> = fs::read_dir(reports)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str());
            name.and_then(|name| name.strip_prefix("muselens-report-")?.strip_suffix(".txt"))
                .is_some_and(|time| {
                    time.len() == 15 && time.bytes().all(|c| c.is_ascii_digit() || c == b'-')
                })
        })
        .collect();
    kept.sort();
    for old in kept.iter().rev().skip(REPORTS) {
        // It is tried again with the next report.
        let _ = fs::remove_file(old);
    }
}

async fn ask(folder: &Path, what: &str) -> Result<Value, Failure> {
    let answer = channel::ask(folder, json!({"ask": what}));
    tokio::time::timeout(ANSWER, answer)
        .await
        .map_err(|_| Failure::away(say!("The app is running but does not answer.")))?
}

pub(super) async fn run(folder: &Path, out: &Out) -> Done {
    if !folder.join("Operations").is_dir() {
        return Err(Failure::away(say!(
            "The app was never used on this computer, so there is nothing to check."
        )));
    }
    let answer = ask(folder, "view").await;
    let mut checks = vec![app(&answer)];
    let mut more = String::new();
    if let Ok(answer) = &answer {
        let view = state(&answer["view"]);
        checks.extend([
            engine(&view),
            server(&view),
            health(&view),
            captions(&view),
            work(&view),
            versions(&view),
        ]);
        checks.extend(unread(&view));
        let machine = ask(folder, "machine").await;
        let machine = machine.map(|answer| for_report(&answer["reading"]));
        let machine = machine.map_or_else(
            |failure| failure.message,
            |machine| watch::machine(&machine),
        );
        for (title, text) in [
            (say!("Now"), watch::words(&view)),
            (say!("Server"), watch::health(&view["health"])),
            (say!("Versions"), watch::version(&view)),
            (say!("This computer"), machine),
            (say!("State (JSON)"), format!("{view:#}")),
        ] {
            let _ = write!(more, "\n\n== {title} ==\n{text}");
        }
    }
    let (found, errors) = checks::records(&app_folder::logs(folder));
    checks.push(errors);
    let summary = checks::summary(&checks);
    let mut content = say!(
        "MuseLens check report\nMade at: {time}\nSystem: {system} {processor}\n\nThis file is only on this computer and was not sent anywhere. It holds no passwords, tokens, cookies,\nsignatures of addresses or photos. It does hold names of profiles, paths of folders and the address\nof the server at home, so look through it before you give it to somebody.\n\n== Summary ==\n{summary}{more}\n\n== Logs ==\n",
        time = show::when(Utc::now()),
        system = std::env::consts::OS,
        processor = std::env::consts::ARCH,
        summary,
        more
    );
    for entry in &found {
        content += &logs::line(entry);
        content.push('\n');
    }
    let facts = checks::facts(&checks);
    match write(folder, &content) {
        Ok(file) => {
            out.tell(&json!({"checks": facts, "file": file}), || {
                say!(
                    "{summary}\n\nReport: {file}",
                    file = file.display(),
                    summary
                )
            });
            Ok(())
        }
        // The summary still helps, and a full disk may be the very problem.
        Err(error) => Err(Failure::refused(
            "not_written",
            say!(
                "{summary}\n\nThe report file could not be written: {why}",
                why = crate::shared::show::why(&error),
                summary
            ),
        )
        .with(json!({"checks": facts}))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_caption_computer_without_work_is_well() {
        let told = |tone: &str, more: Value| {
            let mut captions = json!({"use": {
                "computer": "demo", "model": "demo-vision", "tone": tone, "text": "words",
            }});
            let extra = more.as_object().unwrap().clone();
            captions.as_object_mut().unwrap().extend(extra);
            super::captions(&json!({"engine": {"captions": captions}})).well
        };
        assert_eq!(told("ok", json!({})), Some(true));
        // It rests, or its connection is only being looked at.
        assert_eq!(told("off", json!({})), Some(true));
        assert_eq!(told("warn", json!({})), Some(false));
        assert_eq!(told("off", json!({"stuck": true})), Some(false));
    }
}
