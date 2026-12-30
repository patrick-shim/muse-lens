//! One look at the whole server, for whoever has to find a problem or has just replaced it.
use super::{client::Server, routes, setup, watch};
use crate::{
    outcome::{Done, Failure, Out},
    shared::{
        checks::{self, Check},
        show::{self, text},
    },
};
use muselens_language::say;
use serde_json::{Value, json};
use std::path::Path;

fn rows(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// All of them on one line, or what to say when there are none.
fn listed(all: &[String], none: &str) -> String {
    if all.is_empty() {
        none.into()
    } else {
        all.join(" · ")
    }
}

/// The version that runs, and whether the server has all that it needs.
fn server(alive: &Value, ready: Result<Value, Failure>) -> Check {
    let mut told = say!("Version {version}", version = text(&alive["version"]));
    for (name, key) in [
        (say!("Commit"), "commit"),
        ("DB", "database"),
        (say!("Made at"), "made"),
    ] {
        if !alive[key].is_null() {
            told += &format!(", {name} {}", text(&alive[key]));
        }
    }
    match ready {
        Ok(_) => Check::new(say!("Server"), Some(true), told),
        Err(why) => Check::new(
            say!("Server"),
            Some(false),
            format!("{told}. {}", why.message),
        ),
    }
}

/// The parts that are not well, and the problems of the collections.
fn parts(progress: &Value) -> Check {
    let wrong: Vec<String> = rows(&progress["health"])
        .iter()
        .filter(|part| part["tone"] != "ok")
        .map(|part| text(&part["text"]))
        .chain(rows(&progress["problems"]).iter().map(show::problem))
        .collect();
    let told = listed(
        &wrong,
        say!("Nothing is wrong with the database, the NAS, the backup and collecting"),
    );
    Check::new(say!("State"), Some(wrong.is_empty()), told)
}

fn work(progress: &Value, maintenance: &Value) -> Check {
    let running: Vec<String> = rows(&progress["running"])
        .iter()
        .map(|row| {
            say!(
                "{profile} is being collected ({left} left)",
                profile = text(&row["username"]),
                left = text(&row["photos_left"])
            )
        })
        .collect();
    let waiting = rows(&progress["waiting"])
        .iter()
        .map(|row| format!("{} {}", text(&row["username"]), show::waits(&row["reason"])));
    let all: Vec<String> = running.into_iter().chain(waiting).collect();
    let mut told = listed(&all, say!("Nothing is being done and nothing waits"));
    // Whoever stopped everything may have forgotten it.
    let stopped = maintenance["state"] != "working";
    if stopped {
        told = format!("{} {told}", setup::state(maintenance));
    }
    Check::new(say!("Now"), Some(!stopped), told)
}

/// Which computers are there, and which run another version than the server.
fn computers(progress: &Value, version: &Value) -> Check {
    let all = rows(&progress["computers"]);
    let told: Vec<String> = all
        .iter()
        .map(|computer| {
            let mut told = text(&computer["name"]);
            told += if computer["online"] == true {
                say!(" connected")
            } else {
                say!(" off")
            };
            if computer["version"].is_string() && computer["version"] != *version {
                told += &say!(" (client {version})", version = text(&computer["version"]));
            }
            if computer["waiting"].is_object() {
                told += &format!(", {}", watch::rests(computer));
            }
            told
        })
        .collect();
    Check::new(
        say!("Computers"),
        (!all.is_empty()).then_some(true),
        listed(&told, say!("No computer is connected")),
    )
}

fn archive(facts: &Value) -> Check {
    let name = say!("Check of the NAS");
    if facts["question"].is_object() {
        let files = text(&facts["question"]["files"]);
        let told = say!(
            "{files} files are missing and wait for an answer. See muselens server archive status",
            files
        );
        return Check::new(name, Some(false), told);
    }
    let last = &facts["last"];
    if last.is_null() {
        return Check::new(name, None, say!("It was never done"));
    }
    let when = text(&last["ended_at"]);
    if !last["failed"].is_null() {
        let told = say!(
            "It failed at {when} ({why})",
            why = text(&last["failed"]),
            when
        );
        return Check::new(name, Some(false), told);
    }
    let problems = last["report"]["problem_count"].as_u64().unwrap_or(0);
    Check::new(
        name,
        Some(problems == 0),
        say!(
            "It ended at {when}, with {problems} files to look at",
            when,
            problems
        ),
    )
}

/// A part of the server that did not answer is told too, and the others go on.
fn or_why(
    name: &'static str,
    facts: Result<Value, Failure>,
    look: impl Fn(&Value) -> Check,
) -> Check {
    match facts {
        Ok(facts) => look(&facts),
        Err(why) => Check::new(name, Some(false), why.message),
    }
}

async fn signed_in(server: &Server, version: &Value) -> Vec<Check> {
    let progress = server.to(routes::PROGRESS).done().await;
    let maintenance = server.to(routes::MAINTENANCE).done().await;
    let archive_check = server.to(routes::ARCHIVE_CHECK).done().await;
    let mut all = match progress {
        Ok(progress) => vec![
            parts(&progress),
            or_why(say!("Now"), maintenance, |facts| work(&progress, facts)),
            computers(&progress, version),
        ],
        Err(why) => vec![Check::new(say!("State"), Some(false), why.message)],
    };
    all.push(or_why(say!("Check of the NAS"), archive_check, archive));
    all
}

pub(super) async fn run(server: &mut Server, logs: Option<&Path>, out: &Out) -> Done {
    let alive = server.to(routes::HEALTH).done().await;
    let away = alive.is_err();
    let mut all = Vec::new();
    match alive {
        Ok(alive) => {
            all.push(self::server(&alive, server.to(routes::READY).done().await));
            match server.sign_in().await {
                Ok(()) => {
                    all.extend(signed_in(server, &alive["version"]).await);
                    server.sign_out().await;
                }
                Err(why) => all.push(Check::new(say!("Sign-in"), Some(false), why.message)),
            }
        }
        Err(why) => all.push(Check::new(say!("Server"), Some(false), why.message)),
    }
    all.push(match logs {
        Some(folder) => checks::records(folder).1,
        None => Check::new(
            say!("Recent errors"),
            None,
            say!("Run it inside the container of the server, or add --logs-folder, to see them"),
        ),
    });
    let facts = json!({"checks": checks::facts(&all)});
    let failure = Failure::away(say!("The server does not answer."));
    if away && out.json() {
        return Err(failure.with(facts));
    }
    out.tell(&facts, || checks::summary(&all));
    if away { Err(failure) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_well_is_told_and_the_rest_in_a_word() {
        let well = json!({"health":[{"part":"archive","tone":"ok","text":"fine"}],"problems":[]});
        assert_eq!(parts(&well).well, Some(true));
        let progress = json!({
            "health":[{"part":"archive","tone":"bad","text":"NAS away"}],
            "problems":[{"kind":"problem_of_a_newer_server","count":2}],
            "running":[{"username":"one","photos_left":4}],
            "waiting":[{"username":"two","reason":"archive_unavailable"}],
            "computers":[{"name":"Mac","online":true,"version":"0.0.1"},
                {"name":"PC","online":false,"version":"0.0.2","waiting":{"reason":"rest"}}],
        });
        let found = parts(&progress);
        assert_eq!(found.well, Some(false));
        assert!(found.text.contains("NAS away"), "{}", found.text);
        assert!(found.text.contains("newer_server"), "{}", found.text);

        let working = work(&progress, &json!({"state":"working"}));
        assert_eq!(working.well, Some(true));
        assert_eq!(working.text, "one 받는 중(남은 사진 4) · two NAS 기다림");
        let stopped = work(&progress, &json!({"state":"stopped"}));
        assert_eq!(stopped.well, Some(false));
        assert!(
            stopped.text.starts_with("모두 멈췄습니다."),
            "{}",
            stopped.text
        );

        let computers = computers(&progress, &json!("0.0.1")).text;
        assert!(
            computers.starts_with("Mac 연결됨 · PC 꺼져 있음(클라이언트 0.0.2), "),
            "{computers}"
        );
    }

    #[test]
    fn the_last_check_of_the_nas_is_well_only_when_it_ended_without_a_question() {
        let ended = |last: Value| archive(&json!({"last":last})).well;
        assert_eq!(ended(Value::Null), None);
        assert_eq!(ended(json!({"report":{"problem_count":0}})), Some(true));
        assert_eq!(ended(json!({"report":{"problem_count":1}})), Some(false));
        assert_eq!(ended(json!({"failed":"archive_unavailable"})), Some(false));
        let asks = json!({"question":{"files":2},"last":{"report":{"problem_count":0}}});
        assert_eq!(archive(&asks).well, Some(false));
    }
}
