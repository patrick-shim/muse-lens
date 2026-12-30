//! The check of the whole archive: the database follows the NAS, and no file on it changes.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::show::{self, text},
};
use muselens_language::say;
use muselens_terminal::{Consent, Wait};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub(super) enum Archive {
    /// What it does now, the last results, the next times and a question that waits for an
    /// answer
    Status,
    /// Check the NAS now and bring the database in line. No file on the NAS is changed
    Check {
        /// Only show what would change, and leave the database as it is, too
        #[arg(long, conflicts_with = "full")]
        preview: bool,
        /// Read every file again, also unchanged ones, to find damaged photos. It is done
        /// in parts when it takes long
        #[arg(long)]
        full: bool,
        #[command(flatten)]
        wait: Wait,
    },
    /// Answer whether you deleted the missing photos yourself
    Answer {
        /// Whether you deleted them yourself
        #[arg(value_enum)]
        answer: Answer,
        #[command(flatten)]
        yes: Consent,
    },
    /// See or change when it checks by itself
    Schedule {
        /// Check by itself at the set times
        #[arg(long, conflicts_with = "off")]
        on: bool,
        /// Do not check by itself
        #[arg(long)]
        off: bool,
        /// Hours between quick checks: 1, 2, 3, 4, 6, 8, 12, 24
        #[arg(long, value_name = "hours")]
        every: Option<u8>,
        /// When to begin reading every file again, in the time zone of the server, for
        /// example 03:00
        #[arg(long, value_name = "HH:MM", value_parser = clock)]
        full_at: Option<u16>,
    },
}
#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(super) enum Answer {
    /// You deleted them. The database counts them as gone, too
    Removed,
    /// You did not delete them. The database stays as it is
    Keep,
}
fn clock(text: &str) -> Result<u16, String> {
    let time = text.split_once(':').and_then(|(hours, minutes)| {
        let (hours, minutes) = (hours.parse::<u16>().ok()?, minutes.parse::<u16>().ok()?);
        (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
    });
    time.ok_or_else(|| say!("Write the time like 03:00.").into())
}

fn kind(value: &Value) -> &'static str {
    match value.as_str() {
        Some("full") => say!("Check of every file"),
        Some("preview") => say!("Preview"),
        _ => say!("Quick check"),
    }
}
fn change(value: &Value) -> &'static str {
    match value.as_str() {
        Some("added") => say!("Added"),
        Some("moved") => say!("Moved"),
        Some("edited") => say!("Edited"),
        Some("missing") => say!("Gone"),
        _ => say!("Not seen for the first time"),
    }
}
fn problem(value: &Value) -> &'static str {
    match value.as_str() {
        Some("damaged") => say!("Not the same as when it was saved"),
        Some("unusable") => say!("Does not open as a photo"),
        Some("name_collision") => say!("Its name clashes with another file"),
        Some("name_in_use") => say!("A missing photo has this name"),
        _ => say!("The folder could not be read"),
    }
}
fn rows(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
fn ended(run: &Value) -> String {
    let title = format!("{} {}", kind(&run["kind"]), text(&run["ended_at"]));
    if !run["failed"].is_null() {
        return say!(
            "{title}\nThe check failed ({why}). The database stays as it is.",
            title,
            why = text(&run["failed"])
        );
    }
    let report = &run["report"];
    let numbers = show::table(
        &[
            (say!("Files"), &|row| text(&row["files"])),
            (say!("Added"), &|row| text(&row["added"])),
            (say!("Moved"), &|row| text(&row["moved"])),
            (say!("Edited"), &|row| text(&row["edited"])),
            (say!("Gone"), &|row| text(&row["missing"])),
            (say!("Not seen for the first time"), &|row| {
                text(&row["unseen"])
            }),
            (say!("Later"), &|row| text(&row["later"])),
            (say!("To look at"), &|row| text(&row["problem_count"])),
            (say!("Counts agree"), &|row| text(&row["agrees"])),
        ],
        std::slice::from_ref(report),
    );
    let mut told = format!("{title}\n{numbers}");
    if !rows(&report["changes"]).is_empty() {
        told += &show::table(
            &[
                (say!("Change"), &|row| change(&row["kind"]).into()),
                (say!("File"), &|row| text(&row["path"])),
                (say!("Before"), &|row| text(&row["from"])),
            ],
            rows(&report["changes"]),
        );
    }
    if !rows(&report["problems"]).is_empty() {
        told += &show::table(
            &[
                (say!("To look at"), &|row| problem(&row["kind"]).into()),
                (say!("File"), &|row| text(&row["path"])),
            ],
            rows(&report["problems"]),
        );
    }
    told
}
fn planned(facts: &Value) -> String {
    let schedule = &facts["schedule"];
    let at = schedule["full_at"].as_u64().unwrap_or_default();
    let clock = format!("{:02}:{:02}", at / 60, at % 60);
    let times = say!(
        "quickly every {count} hour, every file daily at {clock} ({zone})|quickly every {count} hours, every file daily at {clock} ({zone})",
        count = text(&schedule["every_hours"]),
        clock,
        zone = crate::shared::time::zone_of(&facts["zone"])
    );
    if schedule["on"] == true {
        say!(
            "Schedule: {times}. Next: {quick}, {full}",
            quick = text(&facts["next_quick"]),
            full = text(&facts["next_full"]),
            times
        )
    } else {
        say!("Schedule: off. When on: {times}", times)
    }
}
fn told(facts: &Value) -> String {
    let mut lines = Vec::new();
    let running = &facts["running"];
    if !running.is_null() {
        let step = match running["step"].as_str() {
            Some("listing") => say!("Reading the list of files"),
            Some("reading") => say!("Reading new and changed files"),
            Some("writing") => say!("Bringing the database in line"),
            Some("rereading") => say!("Reading every file again"),
            _ => say!("It begins soon"),
        };
        let of = running["of"].as_u64().unwrap_or_default();
        let numbers = if of > 0 {
            format!(" {}/{of}", text(&running["done"]))
        } else {
            String::new()
        };
        lines.push(format!("{}: {step}{numbers}", kind(&running["kind"])));
    }
    let question = &facts["question"];
    if !question.is_null() {
        let paths = rows(&question["paths"]).iter().map(text);
        let kept = if question["declined"] == true {
            say!(" They are kept for now.")
        } else {
            ""
        };
        let asked = say!(
            "{count} file is not in its place. If you deleted it yourself, answer removed, otherwise answer keep.|{count} files are not in their places. If you deleted them yourself, answer removed, otherwise answer keep.",
            count = text(&question["files"])
        );
        lines.push(format!(
            "{asked}{kept}\n  {}",
            paths.collect::<Vec<_>>().join("\n  ")
        ));
    }
    lines.push(planned(facts));
    let full = &facts["full"];
    if full["of"].as_u64() > Some(0) {
        lines.push(say!(
            "Check of every file: {done} of {of} done.",
            done = text(&full["done"]),
            of = text(&full["of"])
        ));
    }
    if !full["finished_at"].is_null() {
        lines.push(say!(
            "Every file was last checked at {time}",
            time = text(&full["finished_at"])
        ));
    }
    for name in ["last", "preview"] {
        if !facts[name].is_null() {
            lines.push(ended(&facts[name]));
        }
    }
    lines.join("\n")
}

pub(super) async fn run(server: &Server, command: Archive, out: &Out) -> Done {
    let facts = server.to(routes::ARCHIVE_CHECK).done().await?;
    match command {
        Archive::Status => out.tell(&facts, || told(&facts)),
        Archive::Check {
            preview,
            full,
            wait,
        } => {
            let kind = match (preview, full) {
                (true, _) => "preview",
                (_, true) => "full",
                _ => "quick",
            };
            let body = json!({"request_id": Uuid::new_v4(), "kind": kind});
            let mut facts = server
                .to(routes::ARCHIVE_CHECK_RUN)
                .json(body)
                .done()
                .await?;
            let until = Instant::now() + wait.time();
            while !facts["running"].is_null() && Instant::now() < until {
                tokio::time::sleep(Duration::from_secs(2)).await;
                facts = server.to(routes::ARCHIVE_CHECK).done().await?;
            }
            out.tell(&facts, || told(&facts));
            if wait.wait && !facts["running"].is_null() {
                return Err(Failure::new(
                    Exit::Late,
                    "not_yet",
                    say!("It has not ended yet. The check continues in the server."),
                ));
            }
        }
        Archive::Answer { answer, yes } => {
            let question = &facts["question"];
            if question.is_null() {
                return Err(Failure::new(
                    Exit::Refused,
                    "no_question",
                    say!("No question waits for an answer."),
                ));
            }
            let removed = answer == Answer::Removed;
            if removed {
                let what = say!(
                    "{count} file is counted as gone.|{count} files are counted as gone.",
                    count = text(&question["files"])
                );
                agreed(yes, what, json!({"question": question}))?;
            }
            let body =
                json!({"request_id": Uuid::new_v4(), "until": question["until"], "yes": removed});
            let facts = server
                .to(routes::ARCHIVE_CHECK_ANSWER)
                .json(body)
                .done()
                .await?;
            out.tell(&facts, || told(&facts));
        }
        Archive::Schedule {
            on,
            off,
            every,
            full_at,
        } => {
            let mut schedule = facts["schedule"].clone();
            if on || off {
                schedule["on"] = json!(on);
            }
            if let Some(every) = every {
                schedule["every_hours"] = json!(every);
            }
            if let Some(full_at) = full_at {
                schedule["full_at"] = json!(full_at);
            }
            let facts = if schedule == facts["schedule"] {
                facts
            } else {
                let body = json!({"request_id": Uuid::new_v4(), "schedule": schedule});
                let change = server.to(routes::ARCHIVE_CHECK_SCHEDULE).json(body);
                change.done().await?
            };
            out.tell(&facts, || planned(&facts));
        }
    }
    Ok(())
}
